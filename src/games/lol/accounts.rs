// Osthelia — RiotRelay: League accounts by Riot ID
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderValue, StatusCode},
    response::Response,
};
use serde_json::Value;

use super::valid_region;
use crate::app::AppState;
use crate::game::Game;
use crate::response::{bad_request, db_error, json_response, not_configured};
use crate::riot::{self, RiotFetch};

pub async fn get_by_riot_id(
    State(state): State<Arc<AppState>>,
    Path((region, game_name, tag_line)): Path<(String, String, String)>,
) -> Response {
    let region = match valid_region(&region) {
        Ok(region) => region,
        Err(response) => return response,
    };
    if !valid_riot_id(&game_name, &tag_line) {
        return bad_request("invalid riot id");
    }
    let game = state.game(Game::Lol);
    let (name_key, tag_key) = riot_id_cache_key(&game_name, &tag_line);

    let cached: Option<(String, String)> = match sqlx::query_as(
        "SELECT body, to_char(fetched_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')
         FROM lol_accounts
         WHERE game_name = $1 AND tag_line = $2 AND fetched_at > now() - interval '3 days'",
    )
    .bind(&name_key)
    .bind(&tag_key)
    .fetch_optional(&game.db)
    .await
    {
        Ok(cached) => cached,
        Err(e) => {
            tracing::error!(table = "lol_accounts", name_key, tag_key, error = %e, "cache read failed");
            return db_error();
        }
    };

    if let Some((body, fetched_at)) = cached {
        let mut response = json_response(StatusCode::OK, "HIT", body);
        if let Ok(value) = HeaderValue::from_str(&fetched_at) {
            response.headers_mut().insert("X-Cache-Fetched-At", value);
        }
        return response;
    }

    let Some(key) = game.api_key.as_deref() else {
        return not_configured(Game::Lol, "MISS");
    };
    let url = riot::url(
        account_host(&region),
        "riot/account/v1/accounts/by-riot-id",
        &[&game_name, &tag_line],
    );
    let fetched = riot::fetch(&state.http, url, key).await;
    if let RiotFetch::Ok(body) = &fetched
        && valid_account_body(body)
        && let Err(e) = store_lol_account(&game.db, &name_key, &tag_key, body).await
    {
        tracing::error!(table = "lol_accounts", name_key, tag_key, error = %e, "cache write failed");
        return db_error();
    }
    riot::relay_response(fetched, "MISS", valid_account_body)
}

/// account-v1 only exists on the americas, asia and europe hosts.
fn account_host(region: &str) -> &str {
    if region == "sea" { "asia" } else { region }
}

fn valid_riot_id(game_name: &str, tag_line: &str) -> bool {
    (3..=16).contains(&game_name.chars().count())
        // Control characters are refused by PostgreSQL (NUL) or stripped from
        // URLs (tab, newlines), which would let `..` through.
        && !game_name.contains(|c: char| c == '#' || c == '/' || c.is_control())
        && (3..=5).contains(&tag_line.chars().count())
        && tag_line.chars().all(char::is_alphanumeric)
}

/// Riot IDs are case-insensitive, and the account service is global, so the
/// cache key is the lowercased name and tag without the region.
fn riot_id_cache_key(game_name: &str, tag_line: &str) -> (String, String) {
    (game_name.to_lowercase(), tag_line.to_lowercase())
}

fn valid_account_body(body: &str) -> bool {
    serde_json::from_str::<Value>(body)
        .is_ok_and(|value| value.get("puuid").is_some_and(Value::is_string))
}

async fn store_lol_account(
    db: &sqlx::PgPool,
    game_name: &str,
    tag_line: &str,
    body: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO lol_accounts (game_name, tag_line, body, fetched_at) VALUES ($1, $2, $3, now())
         ON CONFLICT (game_name, tag_line) DO UPDATE SET body = EXCLUDED.body, fetched_at = EXCLUDED.fetched_at",
    )
    .bind(game_name)
    .bind(tag_line)
    .bind(body)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riot_id_length_limits() {
        assert!(!valid_riot_id("ab", "EUW"));
        assert!(valid_riot_id("abc", "EUW"));
        assert!(valid_riot_id(&"a".repeat(16), "EUW"));
        assert!(!valid_riot_id(&"a".repeat(17), "EUW"));
        assert!(!valid_riot_id("Faker", "EU"));
        assert!(valid_riot_id("Faker", "12345"));
        assert!(!valid_riot_id("Faker", "123456"));
    }

    #[test]
    fn riot_id_rejects_forbidden_characters() {
        assert!(!valid_riot_id("Fa#ker", "EUW"));
        assert!(!valid_riot_id("Fa/ker", "EUW"));
        assert!(!valid_riot_id("Faker", "EU-W"));
        assert!(!valid_riot_id("Faker", "EU W"));
    }

    #[test]
    fn riot_id_rejects_control_characters() {
        for name in [
            "abc\0",
            "..\t",
            ".\n.",
            "..\r",
            "Fa\u{7f}ker",
            "Fa\u{85}ker",
        ] {
            assert!(!valid_riot_id(name, "EUW"), "{name:?}");
        }
        assert!(!valid_riot_id("Faker", "EU\0W"));
    }

    #[test]
    fn riot_id_accepts_unicode_names() {
        assert!(valid_riot_id("Hide on bush", "KR1"));
        assert!(valid_riot_id("불꽃 놀이", "KR1"));
        // 16 characters, but more than 16 bytes
        assert!(valid_riot_id(&"é".repeat(16), "EUW"));
    }

    #[test]
    fn account_url_encodes_names() {
        let url = riot::url(
            account_host("europe"),
            "riot/account/v1/accounts/by-riot-id",
            &["Hide on bush", "KR1"],
        );
        assert_eq!(
            url.as_str(),
            "https://europe.api.riotgames.com/riot/account/v1/accounts/by-riot-id/Hide%20on%20bush/KR1"
        );
        let url = riot::url(
            "asia",
            "riot/account/v1/accounts/by-riot-id",
            &["불꽃", "KR1"],
        );
        assert_eq!(
            url.as_str(),
            "https://asia.api.riotgames.com/riot/account/v1/accounts/by-riot-id/%EB%B6%88%EA%BD%83/KR1"
        );
    }

    #[test]
    fn account_name_cannot_change_the_path() {
        let url = riot::url(
            "asia",
            "riot/account/v1/accounts/by-riot-id",
            &["a?b%2F...", "EUW"],
        );
        assert_eq!(url.query(), None);
        assert_eq!(url.path_segments().unwrap().count(), 7);
    }

    #[test]
    fn riot_id_cache_key_ignores_case() {
        assert_eq!(
            riot_id_cache_key("Hide On Bush", "KR1"),
            riot_id_cache_key("hide on bush", "kr1")
        );
        assert_eq!(
            riot_id_cache_key("ÉLAN", "EUW"),
            ("élan".to_string(), "euw".to_string())
        );
    }

    #[test]
    fn sea_uses_the_asia_account_host() {
        assert_eq!(account_host("sea"), "asia");
        assert_eq!(account_host("asia"), "asia");
        assert_eq!(account_host("americas"), "americas");
        assert_eq!(account_host("europe"), "europe");
    }

    #[test]
    fn account_body_needs_a_string_puuid() {
        assert!(valid_account_body(
            r#"{"puuid":"abc","gameName":"Faker","tagLine":"KR1"}"#
        ));
        assert!(!valid_account_body(r#"{"gameName":"Faker"}"#));
        assert!(!valid_account_body(r#"{"puuid":42}"#));
        assert!(!valid_account_body(r#"["abc"]"#));
        assert!(!valid_account_body("not json"));
    }
}
