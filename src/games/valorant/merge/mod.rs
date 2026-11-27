// Osthelia — RiotRelay: merge of remade Valorant matches
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

mod request;
mod rounds;
mod store;

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
};
use sentry::{Hub, SentryFutureExt};
use serde_json::json;
use tracing::Instrument;

use super::matches::{MATCHES, valid_region};
use crate::app::AppState;
use crate::auth::Platform;
use crate::game::Game;
use crate::response::{db_error, json_response, not_configured, unreachable};
use crate::riot::{self, RiotFetch};

/// Builds one match out of round ranges taken from several remade matches
/// (e.g. rounds 1-4 of the first match, then 5-20 of the restarted one).
/// Merging the same rounds again updates the existing merged match.
pub async fn merge_match(
    State(state): State<Arc<AppState>>,
    Extension(platform): Extension<Platform>,
    Path(region): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let region = match valid_region(&region) {
        Ok(region) => region,
        Err(response) => return response,
    };
    let segments = match request::parse_segments(&body) {
        Ok(segments) => segments,
        Err(response) => return response,
    };

    // Sources are fetched concurrently (bounded by the segment limit) and
    // awaited in segment order, which the merge depends on.
    let mut tasks = Vec::with_capacity(segments.len());
    for segment in segments.clone() {
        let state = state.clone();
        let region = region.clone();
        let fetch = async move {
            let value = fetch_source(&state, &region, &segment.match_id).await;
            (segment, value)
        };
        // Spawned tasks keep the request's log fields and Sentry scope.
        let fetch = fetch.bind_hub(Hub::current()).in_current_span();
        tasks.push(tokio::spawn(fetch));
    }

    let mut sources = Vec::with_capacity(tasks.len());
    for task in tasks {
        let (segment, value) = task.await.expect("merge fetch task panicked");
        match value {
            Ok(value) => sources.push((segment, value)),
            Err(response) => return response,
        }
    }

    let new_id = request::merged_id(platform, &segments);
    let merged = match rounds::merge(&sources, &new_id) {
        Ok(merged) => merged,
        Err(response) => return response,
    };

    let db = &state.game(Game::Val).db;
    match store::save(db, &region, platform, &segments, merged).await {
        Ok(body) => json_response(StatusCode::OK, "MERGED", body),
        Err(e) => {
            tracing::error!(region, id = new_id, error = %e, "merged match storage failed");
            db_error()
        }
    }
}

/// One source match, asked to Riot first so the merge reflects the freshest
/// data; falls back to the cache if Riot can't answer (e.g. expired match).
#[allow(clippy::result_large_err)]
async fn fetch_source(
    state: &AppState,
    region: &str,
    id: &str,
) -> Result<serde_json::Value, Response> {
    let game = state.game(Game::Val);
    let fetched = match game.api_key.as_deref() {
        Some(key) => Some(riot::fetch(&state.http, (MATCHES.url)(region, id), key).await),
        None => None,
    };

    let body = match fetched {
        Some(RiotFetch::Ok(body)) if (MATCHES.valid)(&body, id) => {
            // Best effort: the merge can go on without caching the source.
            let _ = MATCHES.store(&game.db, region, id, &body).await;
            body
        }
        failed => match MATCHES.cached(&game.db, region, id).await {
            Ok(Some((body, _))) => {
                tracing::info!(region, id, "merge source served from cache");
                body
            }
            Ok(None) => return Err(source_error(id, failed)),
            Err(_) => return Err(db_error()),
        },
    };

    serde_json::from_str(&body)
        .map_err(|e| rounds::bad_source(&format!("invalid json for match {id}: {e}")))
}

/// Why a source match is available neither from Riot nor from the cache.
fn source_error(id: &str, failed: Option<RiotFetch>) -> Response {
    match failed {
        Some(RiotFetch::Error(status, headers, _)) => {
            let mut response = json_response(
                status,
                "MISS",
                json!({
                    "error": format!("failed to fetch source match {id}"),
                    "riot_status": status.as_u16(),
                })
                .to_string(),
            );
            response.headers_mut().extend(headers);
            response
        }
        Some(RiotFetch::Unreachable(err)) => {
            unreachable("MISS", &format!("source match {id}: {err}"))
        }
        // Only an unusable body gets here: a valid one is merged.
        Some(RiotFetch::Ok(_)) => {
            rounds::bad_source(&format!("invalid riot response for match {id}"))
        }
        None => not_configured(Game::Val, "MISS"),
    }
}
