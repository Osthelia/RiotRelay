// Osthelia — RiotRelay: Valorant routes
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

mod accounts;
mod matches;
mod matchlists;
mod merge;

use std::sync::Arc;

use axum::{
    Router,
    routing::{get, post},
};

use crate::app::AppState;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/match/{region}/{id}", get(matches::get_match))
        .route("/match/{region}/{id}/renew", post(matches::renew_match))
        .route("/match/{region}/merge", post(merge::merge_match))
        .route(
            "/matches/{region}/by-puuid/{puuid}",
            get(matchlists::get_by_puuid),
        )
        .route(
            "/account/{region}/by-riot-id/{game_name}/{tag_line}",
            get(accounts::get_by_riot_id),
        )
}
