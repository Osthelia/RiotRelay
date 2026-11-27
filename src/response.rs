// Osthelia — RiotRelay: JSON responses
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use axum::{
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::game::Game;

/// Every response carries `X-Cache`, telling how the cache was involved.
pub fn json_response(status: StatusCode, cache_header: &str, body: String) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(cache_header) {
        headers.insert("X-Cache", value);
    }
    (status, headers, body).into_response()
}

pub fn error_response(status: StatusCode, cache_header: &str, error: &str) -> Response {
    json_response(status, cache_header, json!({ "error": error }).to_string())
}

pub fn bad_request(error: &str) -> Response {
    error_response(StatusCode::BAD_REQUEST, "NONE", error)
}

pub fn db_error() -> Response {
    error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        "ERROR",
        "cache database unavailable",
    )
}

pub fn not_configured(game: Game, cache_header: &str) -> Response {
    error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        cache_header,
        game.not_configured_error(),
    )
}

pub fn unreachable(cache_header: &str, err: &str) -> Response {
    error_response(
        StatusCode::BAD_GATEWAY,
        cache_header,
        &format!("riot api unreachable: {err}"),
    )
}

/// Lowercases the region and checks it against `allowed`. It ends up in the
/// Riot hostname, so anything else is rejected before it can redirect the
/// request (and the API key) elsewhere.
#[allow(clippy::result_large_err)]
pub fn parse_region(region: &str, allowed: &[&str]) -> Result<String, Response> {
    let region = region.to_ascii_lowercase();
    if allowed.contains(&region.as_str()) {
        Ok(region)
    } else {
        Err(json_response(
            StatusCode::BAD_REQUEST,
            "NONE",
            json!({ "error": "invalid region", "allowed": allowed }).to_string(),
        ))
    }
}
