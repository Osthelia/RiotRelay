// Osthelia — RiotRelay: Valorant match-v1 cache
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

use crate::app::AppState;
use crate::auth::Platform;
use crate::cache::Resource;
use crate::game::Game;
use crate::response::{bad_request, parse_region};
use crate::riot;

/// Valorant match-v1 routing regions.
const REGIONS: &[&str] = &["ap", "br", "esports", "eu", "kr", "latam", "na"];

pub const MATCHES: Resource = Resource {
    game: Game::Val,
    table: "val_matches",
    url: match_url,
    valid: valid_body,
    require_store: false,
};

fn match_url(region: &str, id: &str) -> Url {
    riot::url(region, "val/match/v1/matches", &[id])
}

#[allow(clippy::result_large_err)]
pub fn valid_region(region: &str) -> Result<String, Response> {
    parse_region(region, REGIONS)
}

/// A match-v1 body naming the requested match.
fn valid_body(body: &str, id: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|value| {
        value
            .pointer("/matchInfo/matchId")
            .and_then(Value::as_str)
            .is_some_and(|match_id| match_id.eq_ignore_ascii_case(id))
    })
}

/// Riot match ids are ASCII word chars and hyphens. Anything else (such as an
/// encoded `../`) could redirect the request to another Riot endpoint.
pub fn valid_match_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// True for IDs created by a merge: Riot never issued them, so they must never
/// be fetched from or renewed against its API.
pub fn is_merged_id(id: &str) -> bool {
    Platform::ALL
        .iter()
        .any(|platform| id.starts_with(platform.merged_id_prefix()))
}

#[allow(clippy::result_large_err)]
fn validate(region: &str, id: &str) -> Result<String, Response> {
    let region = valid_region(region)?;
    if !valid_match_id(id) {
        return Err(bad_request("invalid match id"));
    }
    Ok(region)
}

pub async fn get_match(
    State(state): State<Arc<AppState>>,
    Path((region, id)): Path<(String, String)>,
) -> Response {
    match validate(&region, &id) {
        Ok(region) => {
            let fetchable = !is_merged_id(&id);
            MATCHES.get(&state, &region, &id, fetchable).await
        }
        Err(response) => response,
    }
}

pub async fn renew_match(
    State(state): State<Arc<AppState>>,
    Path((region, id)): Path<(String, String)>,
) -> Response {
    let region = match validate(&region, &id) {
        Ok(region) => region,
        Err(response) => return response,
    };
    if is_merged_id(&id) {
        return bad_request("merged matches cannot be renewed");
    }
    MATCHES.renew(&state, &region, &id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_body_must_name_the_requested_match() {
        let body = r#"{"matchInfo":{"matchId":"abc-1"}}"#;
        assert!(valid_body(body, "abc-1"));
        assert!(valid_body(body, "ABC-1"));
        assert!(!valid_body(body, "abc-2"));
        for body in ["", "{}", "not json", r#"{"matchInfo":{"matchId":"abc-1""#] {
            assert!(!valid_body(body, "abc-1"), "{body:?}");
        }
    }
}
