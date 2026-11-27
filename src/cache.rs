// Osthelia — RiotRelay: read and renew flows of resources cached under (region, match_id)
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use axum::{
    http::{HeaderValue, StatusCode},
    response::Response,
};
use reqwest::Url;
use sqlx::{AssertSqlSafe, postgres::PgPool};

use crate::app::AppState;
use crate::game::Game;
use crate::response::{db_error, error_response, json_response, not_configured};
use crate::riot::{self, RiotFetch};

pub struct Resource {
    pub game: Game,
    /// Trusted table name, interpolated into the queries.
    pub table: &'static str,
    /// Riot URL of an already validated region and id.
    pub url: fn(&str, &str) -> Url,
    /// Whether a Riot body is worth caching for this id.
    pub valid: fn(&str, &str) -> bool,
    /// Whether failing to cache a fetched body fails the request.
    pub require_store: bool,
}

impl Resource {
    /// The cached body and its fetch date.
    pub async fn cached(
        &self,
        db: &PgPool,
        region: &str,
        id: &str,
    ) -> Result<Option<(String, String)>, sqlx::Error> {
        let sql = format!(
            "SELECT body, to_char(fetched_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             FROM {} WHERE region = $1 AND match_id = $2",
            self.table
        );
        sqlx::query_as(AssertSqlSafe(sql))
            .bind(region)
            .bind(id)
            .fetch_optional(db)
            .await
            .inspect_err(|e| {
                tracing::error!(table = self.table, region, id, error = %e, "cache read failed")
            })
    }

    pub async fn store(
        &self,
        db: &PgPool,
        region: &str,
        id: &str,
        body: &str,
    ) -> Result<(), sqlx::Error> {
        let sql = format!(
            "INSERT INTO {} (region, match_id, body, fetched_at) VALUES ($1, $2, $3, now())
             ON CONFLICT (region, match_id) DO UPDATE SET body = EXCLUDED.body, fetched_at = EXCLUDED.fetched_at",
            self.table
        );
        sqlx::query(AssertSqlSafe(sql))
            .bind(region)
            .bind(id)
            .bind(body)
            .execute(db)
            .await
            .map(|_| tracing::info!(table = self.table, region, id, "cache written"))
            .inspect_err(|e| {
                tracing::error!(table = self.table, region, id, error = %e, "cache write failed")
            })
    }

    /// Serves the cached copy, else fetches it from Riot and caches it. With
    /// `fetchable` false the id only ever exists in the cache.
    pub async fn get(&self, state: &AppState, region: &str, id: &str, fetchable: bool) -> Response {
        let game = state.game(self.game);
        match self.cached(&game.db, region, id).await {
            Ok(Some((body, fetched_at))) => {
                let mut response = json_response(StatusCode::OK, "HIT", body);
                if let Ok(value) = HeaderValue::from_str(&fetched_at) {
                    response.headers_mut().insert("X-Cache-Fetched-At", value);
                }
                return response;
            }
            Ok(None) => {}
            Err(_) => return db_error(),
        }

        if !fetchable {
            return error_response(StatusCode::NOT_FOUND, "MISS", "match not found");
        }
        let Some(key) = game.api_key.as_deref() else {
            return not_configured(self.game, "MISS");
        };

        let fetched = riot::fetch(&state.http, (self.url)(region, id), key).await;
        if let RiotFetch::Ok(body) = &fetched
            && (self.valid)(body, id)
            && self.store(&game.db, region, id, body).await.is_err()
            && self.require_store
        {
            return db_error();
        }
        riot::relay_response(fetched, "MISS", |body| (self.valid)(body, id))
    }

    /// Fetches from Riot again and only then replaces the cached copy, which is
    /// left untouched if Riot fails (matches eventually expire on their side).
    pub async fn renew(&self, state: &AppState, region: &str, id: &str) -> Response {
        let game = state.game(self.game);
        let existed = match self.cached(&game.db, region, id).await {
            Ok(cached) => cached.is_some(),
            Err(_) => return db_error(),
        };

        let mut response = match game.api_key.as_deref() {
            None => not_configured(self.game, "RENEW-FAILED"),
            Some(key) => match riot::fetch(&state.http, (self.url)(region, id), key).await {
                RiotFetch::Ok(body) if (self.valid)(&body, id) => {
                    if self.store(&game.db, region, id, &body).await.is_err() && self.require_store
                    {
                        return db_error();
                    }
                    return json_response(StatusCode::OK, "RENEWED", body);
                }
                failed => riot::relay_response(failed, "RENEW-FAILED", |_| false),
            },
        };

        response.headers_mut().insert(
            "X-Cache-Preserved",
            HeaderValue::from_static(if existed { "true" } else { "false" }),
        );
        response
    }
}
