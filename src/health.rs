// Osthelia — RiotRelay: health endpoints
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

//! Unauthenticated so orchestrators can probe them. A database outage is
//! reported rather than silently masked as a cache miss.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::app::AppState;
use crate::game::Game;
use crate::response::error_response;

/// Shorter than the 5 second timeout of the Docker health check.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

fn version() -> String {
    std::env::var("APP_VERSION").unwrap_or_else(|_| "dev".to_string())
}

/// Whether the game's database answers in time and holds its tables.
async fn database_up(state: &AppState, game: Game) -> bool {
    let context = state.game(game);
    let probe = sqlx::query("SELECT 1").execute(&context.db);
    let error = match tokio::time::timeout(PROBE_TIMEOUT, probe).await {
        Ok(Ok(_)) if context.schema_ready.load(Ordering::Relaxed) => return true,
        Ok(Ok(_)) => "tables not created yet".to_string(),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "timed out".to_string(),
    };
    // A warning only: probes repeat every few seconds during an outage.
    tracing::warn!(game = game.prefix(), error, "database down");
    false
}

/// Fails only when no database answers, so one game's outage does not take the
/// whole relay out of service. `val` / `lol` tell whether a Riot key is set.
pub async fn general(State(state): State<Arc<AppState>>) -> Response {
    let (val_up, lol_up) = tokio::join!(
        database_up(&state, Game::Val),
        database_up(&state, Game::Lol)
    );
    if !val_up && !lol_up {
        return (StatusCode::SERVICE_UNAVAILABLE, "db unavailable").into_response();
    }
    Json(json!({
        "status": if val_up && lol_up { "ok" } else { "degraded" },
        "version": version(),
        "val": state.game(Game::Val).api_key.is_some(),
        "lol": state.game(Game::Lol).api_key.is_some(),
    }))
    .into_response()
}

pub async fn game(State(state): State<Arc<AppState>>, Path(name): Path<String>) -> Response {
    let Some(game) = Game::ALL.into_iter().find(|game| game.prefix() == name) else {
        return error_response(StatusCode::NOT_FOUND, "NONE", "unknown game");
    };
    let up = database_up(&state, game).await;
    let status = if up {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = Json(json!({
        "status": if up { "ok" } else { "db unavailable" },
        "game": game.prefix(),
        "version": version(),
        "apiKey": state.game(game).api_key.is_some(),
    }));
    (status, body).into_response()
}
