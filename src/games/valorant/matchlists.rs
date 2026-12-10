// Osthelia — RiotRelay: Valorant matchlist of a player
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
use serde_json::Value;

use super::matches::valid_region;
use crate::app::AppState;
use crate::game::Game;
use crate::games::valid_puuid;
use crate::response::{bad_request, not_configured};
use crate::riot;

/// `X-Cache` value for routes that never touch the cache.
const BYPASS: &str = "BYPASS";

pub async fn get_by_puuid(
    State(state): State<Arc<AppState>>,
    Path((region, puuid)): Path<(String, String)>,
) -> Response {
    let region = match valid_region(&region) {
        Ok(region) => region,
        Err(response) => return response,
    };
    if !valid_puuid(&puuid) {
        return bad_request("invalid puuid");
    }
    let Some(key) = state.game(Game::Val).api_key.as_deref() else {
        return not_configured(Game::Val, BYPASS);
    };
    let url = matchlist_url(&region, &puuid);
    riot::relay_response(riot::fetch(&state.http, url, key).await, BYPASS, valid_body)
}

fn matchlist_url(region: &str, puuid: &str) -> Url {
    riot::url(region, "val/match/v1/matchlists/by-puuid", &[puuid])
}

fn valid_body(body: &str) -> bool {
    serde_json::from_str::<Value>(body)
        .is_ok_and(|value| value.get("history").is_some_and(Value::is_array))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matchlist_url_uses_the_match_region() {
        assert_eq!(
            matchlist_url("esports", "abc-DEF_123").as_str(),
            "https://esports.api.riotgames.com/val/match/v1/matchlists/by-puuid/abc-DEF_123"
        );
    }

    #[test]
    fn matchlist_body_needs_a_history_array() {
        assert!(valid_body(r#"{"puuid":"abc","history":[]}"#));
        assert!(!valid_body(r#"{"puuid":"abc"}"#));
        assert!(!valid_body(r#"{"history":{}}"#));
        assert!(!valid_body("not json"));
    }
}
