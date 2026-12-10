// Osthelia — RiotRelay: Valorant accounts by Riot ID
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    response::Response,
};
use reqwest::Url;

use crate::app::AppState;
use crate::game::Game;
use crate::games::{valid_account_body, valid_riot_id};
use crate::response::{bad_request, not_configured, parse_region};
use crate::riot;

/// account-v1 routing regions, `esports` has its own accounts.
const REGIONS: &[&str] = &["americas", "asia", "europe", "esports"];

/// `X-Cache` value for routes that never touch the cache.
const BYPASS: &str = "BYPASS";

/// Never cached: the PUUID behind an esports Riot ID can change.
pub async fn get_by_riot_id(
    State(state): State<Arc<AppState>>,
    Path((region, game_name, tag_line)): Path<(String, String, String)>,
) -> Response {
    let region = match parse_region(&region, REGIONS) {
        Ok(region) => region,
        Err(response) => return response,
    };
    if !valid_riot_id(&game_name, &tag_line) {
        return bad_request("invalid riot id");
    }
    let Some(key) = state.game(Game::Val).api_key.as_deref() else {
        return not_configured(Game::Val, BYPASS);
    };
    let url = account_url(&region, &game_name, &tag_line);
    riot::relay_response(
        riot::fetch(&state.http, url, key).await,
        BYPASS,
        valid_account_body,
    )
}

fn account_url(region: &str, game_name: &str, tag_line: &str) -> Url {
    riot::url(
        region,
        "riot/account/v1/accounts/by-riot-id",
        &[game_name, tag_line],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_url_encodes_the_name() {
        assert_eq!(
            account_url("esports", "SEN zekken", "EPVAL").as_str(),
            "https://esports.api.riotgames.com/riot/account/v1/accounts/by-riot-id/SEN%20zekken/EPVAL"
        );
    }
}
