// Osthelia — RiotRelay: Riot API client
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::time::Instant;

use axum::{
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::Response,
};
use reqwest::Url;

use crate::response::{error_response, json_response, unreachable};

/// Riot rate-limit / retry headers relayed to the caller so it can honour
/// Riot's backoff instead of hammering the shared quota.
const FORWARDED_HEADERS: &[&str] = &[
    "retry-after",
    "x-app-rate-limit",
    "x-app-rate-limit-count",
    "x-method-rate-limit",
    "x-method-rate-limit-count",
    "x-rate-limit-type",
];

pub enum RiotFetch {
    /// Riot answered 200 with this body.
    Ok(String),
    /// Riot answered with an error status, with its rate-limit headers.
    Error(StatusCode, HeaderMap, String),
    /// Network / transport failure reaching Riot.
    Unreachable(String),
}

/// `https://{host}.api.riotgames.com/{base}/{segments...}` with every segment
/// percent-encoded, so request input stays one segment. `host` and `base` must
/// be trusted values, never request input.
pub fn url(host: &str, base: &str, segments: &[&str]) -> Url {
    let mut url = Url::parse(&format!("https://{host}.api.riotgames.com/{base}"))
        .expect("host and base are trusted values");
    url.path_segments_mut()
        .expect("https URLs have path segments")
        .extend(segments);
    url
}

pub async fn fetch(http: &reqwest::Client, url: Url, api_key: &str) -> RiotFetch {
    // The key travels in a header, so the URL is safe to log.
    let target = url.to_string();
    let started = Instant::now();
    let resp = match http.get(url).header("X-Riot-Token", api_key).send().await {
        Ok(resp) => resp,
        Err(e) => {
            tracing::error!(url = target, error = %e, "riot unreachable");
            return RiotFetch::Unreachable(e.to_string());
        }
    };

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let forwarded = forwarded_headers(resp.headers());
    let body = match resp.text().await {
        Ok(body) => body,
        // A truncated 200 must not pass for the resource.
        Err(e) if status.is_success() => {
            tracing::error!(url = target, error = %e, "riot answer cut off");
            return RiotFetch::Unreachable(e.to_string());
        }
        // The status and rate-limit headers matter more than an error's body.
        Err(_) => String::new(),
    };
    log_answer(&target, status, started.elapsed().as_millis() as u64);
    if status.is_success() {
        RiotFetch::Ok(body)
    } else {
        RiotFetch::Error(status, forwarded, body)
    }
}

/// A rejected key or a Riot failure needs attention, so it is an error.
fn log_answer(url: &str, status: StatusCode, duration_ms: u64) {
    let status = status.as_u16();
    macro_rules! write {
        ($level:ident, $message:literal) => {
            tracing::$level!(url, status, duration_ms, $message)
        };
    }
    match status {
        401 | 403 => write!(error, "riot rejected the api key"),
        429 => write!(warn, "riot rate limit reached"),
        500.. => write!(error, "riot server error"),
        _ => write!(info, "riot answered"),
    }
}

/// Copies the rate-limit / retry headers we relay from a Riot response.
fn forwarded_headers(src: &reqwest::header::HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::new();
    for &name in FORWARDED_HEADERS {
        if let Some(value) = src.get(name)
            && let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.as_bytes()), value.to_str())
            && let Ok(value) = HeaderValue::from_str(value)
        {
            out.insert(name, value);
        }
    }
    out
}

/// Turns a Riot answer into a response: a 200 passes `valid` or becomes
/// `invalid_riot_response`, errors and rate-limit headers pass through.
pub fn relay_response(
    fetched: RiotFetch,
    cache_header: &str,
    valid: impl Fn(&str) -> bool,
) -> Response {
    match fetched {
        RiotFetch::Ok(body) if valid(&body) => json_response(StatusCode::OK, cache_header, body),
        RiotFetch::Ok(_) => {
            tracing::error!("invalid riot response");
            error_response(
                StatusCode::BAD_GATEWAY,
                cache_header,
                "invalid_riot_response",
            )
        }
        RiotFetch::Error(status, headers, body) => {
            let mut response = json_response(status, cache_header, body);
            response.headers_mut().extend(headers);
            response
        }
        RiotFetch::Unreachable(err) => unreachable(cache_header, &err),
    }
}
