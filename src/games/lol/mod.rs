// Osthelia — RiotRelay: League routes
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

mod accounts;
mod match_ids;
mod matches;

use std::sync::Arc;

use axum::{
    Router,
    response::Response,
    routing::{get, post},
};

use crate::app::AppState;
use crate::response::parse_region;

const REGIONS: &[&str] = &["americas", "asia", "europe", "sea"];

#[allow(clippy::result_large_err)]
fn valid_region(region: &str) -> Result<String, Response> {
    parse_region(region, REGIONS)
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/match/{region}/{id}", get(matches::get_match))
        .route("/match/{region}/{id}/renew", post(matches::renew_match))
        .route("/match/{region}/{id}/timeline", get(matches::get_timeline))
        .route(
            "/match/{region}/{id}/timeline/renew",
            post(matches::renew_timeline),
        )
        .route(
            "/matches/{region}/by-puuid/{puuid}",
            get(match_ids::get_by_puuid),
        )
        .route(
            "/account/{region}/by-riot-id/{game_name}/{tag_line}",
            get(accounts::get_by_riot_id),
        )
}
