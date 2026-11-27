// Osthelia — RiotRelay: League match IDs of a player
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::{collections::HashMap, sync::Arc};

use axum::{
    extract::{Path, Query, State},
    response::Response,
};
use reqwest::Url;
use serde_json::Value;

use super::valid_region;
use crate::app::AppState;
use crate::game::Game;
use crate::response::{bad_request, not_configured};
use crate::riot;

/// `X-Cache` value for routes that never touch the cache.
const BYPASS: &str = "BYPASS";

/// Queue types accepted by `matches/by-puuid`.
const MATCH_TYPES: [&str; 4] = ["ranked", "normal", "tourney", "tutorial"];

const DEFAULT_MATCH_COUNT: u64 = 20;

pub async fn get_by_puuid(
    State(state): State<Arc<AppState>>,
    Path((region, puuid)): Path<(String, String)>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let region = match valid_region(&region) {
        Ok(region) => region,
        Err(response) => return response,
    };
    if !valid_puuid(&puuid) {
        return bad_request("invalid puuid");
    }
    let query = match parse_match_query(&params) {
        Ok(query) => query,
        Err(name) => return bad_request(&format!("invalid {name}")),
    };
    let Some(key) = state.game(Game::Lol).api_key.as_deref() else {
        return not_configured(Game::Lol, BYPASS);
    };
    let url = match_ids_url(&region, &puuid, &query);
    riot::relay_response(
        riot::fetch(&state.http, url, key).await,
        BYPASS,
        valid_match_ids_body,
    )
}

/// Riot PUUIDs are 78 characters of `A-Za-z0-9_-`.
fn valid_puuid(puuid: &str) -> bool {
    (1..=100).contains(&puuid.len())
        && puuid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_match_ids_body(body: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|value| {
        value
            .as_array()
            .is_some_and(|ids| ids.iter().all(Value::is_string))
    })
}

fn parse_number(
    params: &HashMap<String, String>,
    name: &'static str,
) -> Result<Option<u64>, &'static str> {
    params
        .get(name)
        .map(|value| value.parse::<u64>().map_err(|_| name))
        .transpose()
}

/// Rebuilds the Riot query from the whitelisted parameters only. Values are
/// re-serialized from their parsed form; the raw query string is never
/// forwarded. On failure returns the name of the offending parameter.
fn parse_match_query(
    params: &HashMap<String, String>,
) -> Result<Vec<(&'static str, String)>, &'static str> {
    let mut pairs = Vec::new();
    if let Some(value) = params.get("type") {
        let match_type = MATCH_TYPES
            .iter()
            .find(|allowed| **allowed == value)
            .ok_or("type")?;
        pairs.push(("type", match_type.to_string()));
    }
    let start_time = parse_number(params, "startTime")?;
    let end_time = parse_number(params, "endTime")?;
    if let (Some(start), Some(end)) = (start_time, end_time)
        && end <= start
    {
        return Err("endTime");
    }
    for (name, value) in [("startTime", start_time), ("endTime", end_time)] {
        if let Some(value) = value {
            pairs.push((name, value.to_string()));
        }
    }
    if let Some(start) = parse_number(params, "start")? {
        pairs.push(("start", start.to_string()));
    }
    let count = parse_number(params, "count")?.unwrap_or(DEFAULT_MATCH_COUNT);
    if !(1..=100).contains(&count) {
        return Err("count");
    }
    pairs.push(("count", count.to_string()));
    Ok(pairs)
}

fn match_ids_url(region: &str, puuid: &str, query: &[(&str, String)]) -> Url {
    let mut url = riot::url(region, "lol/match/v5/matches/by-puuid", &[puuid, "ids"]);
    url.query_pairs_mut()
        .extend_pairs(query.iter().map(|(name, value)| (*name, value.as_str())));
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn query(pairs: &[(&str, &str)]) -> Result<Vec<(&'static str, String)>, &'static str> {
        parse_match_query(&params(pairs))
    }

    #[test]
    fn query_defaults_to_count_20() {
        assert_eq!(query(&[]), Ok(vec![("count", "20".to_string())]));
    }

    #[test]
    fn query_accepts_every_parameter() {
        let pairs = query(&[
            ("type", "tourney"),
            ("startTime", "100"),
            ("endTime", "200"),
            ("start", "5"),
            ("count", "100"),
        ])
        .unwrap();
        assert_eq!(
            pairs,
            vec![
                ("type", "tourney".to_string()),
                ("startTime", "100".to_string()),
                ("endTime", "200".to_string()),
                ("start", "5".to_string()),
                ("count", "100".to_string()),
            ]
        );
    }

    #[test]
    fn query_rejects_invalid_values() {
        assert_eq!(query(&[("type", "aram")]), Err("type"));
        assert_eq!(query(&[("type", "Ranked")]), Err("type"));
        assert_eq!(query(&[("count", "0")]), Err("count"));
        assert_eq!(query(&[("count", "101")]), Err("count"));
        assert_eq!(query(&[("count", "x")]), Err("count"));
        assert_eq!(query(&[("start", "-1")]), Err("start"));
        assert_eq!(query(&[("startTime", "soon")]), Err("startTime"));
        assert_eq!(query(&[("endTime", "1.5")]), Err("endTime"));
    }

    #[test]
    fn query_requires_end_time_after_start_time() {
        assert_eq!(
            query(&[("startTime", "200"), ("endTime", "200")]),
            Err("endTime")
        );
        assert_eq!(
            query(&[("startTime", "200"), ("endTime", "100")]),
            Err("endTime")
        );
        assert!(query(&[("endTime", "100")]).is_ok());
    }

    #[test]
    fn query_drops_extra_parameters() {
        let pairs = query(&[("count", "5"), ("api_key", "secret"), ("foo", "bar")]).unwrap();
        assert_eq!(pairs, vec![("count", "5".to_string())]);
    }

    #[test]
    fn query_reserializes_parsed_numbers() {
        let pairs = query(&[("start", "+7")]).unwrap();
        assert_eq!(pairs[0], ("start", "7".to_string()));
    }

    #[test]
    fn match_ids_url_is_rebuilt_from_whitelisted_pairs() {
        let pairs = query(&[("type", "ranked"), ("count", "3"), ("x", "1&y=2")]).unwrap();
        let url = match_ids_url("sea", "abc-DEF_123", &pairs);
        assert_eq!(
            url.as_str(),
            "https://sea.api.riotgames.com/lol/match/v5/matches/by-puuid/abc-DEF_123/ids?type=ranked&count=3"
        );
    }

    #[test]
    fn puuid_format() {
        assert!(valid_puuid(&"aB3-_".repeat(15)));
        assert!(valid_puuid("a"));
        assert!(valid_puuid(&"a".repeat(100)));
        assert!(!valid_puuid(""));
        assert!(!valid_puuid(&"a".repeat(101)));
        assert!(!valid_puuid("abc/def"));
        assert!(!valid_puuid("abc.def"));
        assert!(!valid_puuid("abc def"));
        assert!(!valid_puuid("abc%2Fdef"));
        assert!(!valid_puuid("püuid"));
    }

    #[test]
    fn match_ids_body_needs_an_array_of_strings() {
        assert!(valid_match_ids_body(r#"["EUW1_1","EUW1_2"]"#));
        assert!(valid_match_ids_body("[]"));
        assert!(!valid_match_ids_body(r#"["EUW1_1",2]"#));
        assert!(!valid_match_ids_body(r#"{"ids":["EUW1_1"]}"#));
        assert!(!valid_match_ids_body("not json"));
    }
}
