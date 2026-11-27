// Osthelia — RiotRelay: League Match-V5 matches and timelines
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

use super::valid_region;
use crate::app::AppState;
use crate::cache::Resource;
use crate::game::Game;
use crate::response::bad_request;
use crate::riot;

const MATCHES: Resource = Resource {
    game: Game::Lol,
    table: "lol_matches",
    url: match_url,
    valid: valid_body,
    require_store: true,
};

const TIMELINES: Resource = Resource {
    game: Game::Lol,
    table: "lol_timelines",
    url: timeline_url,
    valid: valid_timeline_body,
    require_store: true,
};

fn match_url(region: &str, id: &str) -> Url {
    riot::url(region, "lol/match/v5/matches", &[id])
}

fn timeline_url(region: &str, id: &str) -> Url {
    riot::url(region, "lol/match/v5/matches", &[id, "timeline"])
}

fn platform_region(platform: &str) -> Option<&'static str> {
    match platform {
        "NA1" | "BR1" | "LA1" | "LA2" => Some("americas"),
        "EUW1" | "EUN1" | "TR1" | "RU" | "ME1" => Some("europe"),
        "KR" | "JP1" => Some("asia"),
        "OC1" | "PH2" | "SG2" | "TH2" | "TW2" | "VN2" => Some("sea"),
        _ => None,
    }
}

fn valid_id(region: &str, id: &str) -> bool {
    let Some((platform, number)) = id.split_once('_') else {
        return false;
    };
    id.len() <= 64
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && platform_region(platform) == Some(region)
}

fn valid_body(body: &str, id: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    value.pointer("/metadata/matchId").and_then(Value::as_str) == Some(id)
        && value
            .pointer("/info/participants")
            .is_some_and(Value::is_array)
        && value.pointer("/info/teams").is_some_and(Value::is_array)
}

fn valid_timeline_body(body: &str, id: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    value.pointer("/metadata/matchId").and_then(Value::as_str) == Some(id)
        && value.pointer("/info/frames").is_some_and(Value::is_array)
}

#[allow(clippy::result_large_err)]
fn validate(region: &str, id: &str) -> Result<String, Response> {
    let region = valid_region(region)?;
    if !valid_id(&region, id) {
        return Err(bad_request("invalid match id or region mismatch"));
    }
    Ok(region)
}

pub async fn get_match(
    State(state): State<Arc<AppState>>,
    Path((region, id)): Path<(String, String)>,
) -> Response {
    match validate(&region, &id) {
        Ok(region) => MATCHES.get(&state, &region, &id, true).await,
        Err(response) => response,
    }
}

pub async fn renew_match(
    State(state): State<Arc<AppState>>,
    Path((region, id)): Path<(String, String)>,
) -> Response {
    match validate(&region, &id) {
        Ok(region) => MATCHES.renew(&state, &region, &id).await,
        Err(response) => response,
    }
}

pub async fn get_timeline(
    State(state): State<Arc<AppState>>,
    Path((region, id)): Path<(String, String)>,
) -> Response {
    match validate(&region, &id) {
        Ok(region) => TIMELINES.get(&state, &region, &id, true).await,
        Err(response) => response,
    }
}

pub async fn renew_timeline(
    State(state): State<Arc<AppState>>,
    Path((region, id)): Path<(String, String)>,
) -> Response {
    match validate(&region, &id) {
        Ok(region) => TIMELINES.renew(&state, &region, &id).await,
        Err(response) => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_id_must_belong_to_the_region() {
        assert!(valid_id("europe", "EUW1_123"));
        assert!(!valid_id("asia", "EUW1_123"));
        assert!(!valid_id("europe", "EUW1_12/3"));
        assert!(!valid_id("europe", "EUW1_"));
    }

    #[test]
    fn urls_are_built_from_the_id() {
        assert_eq!(
            timeline_url("europe", "EUW1_1").as_str(),
            "https://europe.api.riotgames.com/lol/match/v5/matches/EUW1_1/timeline"
        );
    }
}
