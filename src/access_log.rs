// Osthelia — RiotRelay: request logging
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::error::Error as _;
use std::net::SocketAddr;
use std::time::Instant;

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{ConnectInfo, FromRequestParts, MatchedPath, RawPathParams, Request},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::Response,
};
use http_body_util::LengthLimitError;
use tracing::{Instrument, Span, field};

use crate::response::error_response;
use crate::telemetry::{ACCESS_LOG, REQUEST_SPAN};

/// Largest request body accepted, the same as axum's default.
const MAX_BODY: usize = 2 * 1024 * 1024;
/// Bodies are cut after this many characters in the logs.
const MAX_LOGGED: usize = 4096;
const REQUEST_ID: &str = "x-request-id";

/// Writes one line per request, with the caller, the arguments, the status and
/// the cache outcome. Logs written while handling it carry the same fields.
/// Successful health checks are only written at the debug level.
pub async fn log_request(req: Request, next: Next) -> Response {
    let started = Instant::now();
    let request_id = request_id(req.headers());
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_string());
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_string());

    let health = route
        .as_deref()
        .is_some_and(|route| route.starts_with("/health"));

    let span = tracing::info_span!(
        REQUEST_SPAN,
        request_id = %request_id,
        method = %req.method(),
        path = %req.uri().path(),
        query = req.uri().query(),
        route = route.as_deref(),
        platform = field::Empty,
        params = field::Empty,
        body = field::Empty,
        peer = peer.as_deref(),
        user_agent = header_str(req.headers(), header::USER_AGENT.as_str()),
    );
    sentry::configure_scope(|scope| scope.set_tag("request_id", &request_id));

    async move {
        let response = next.run(req).await;
        let (mut response, error) = read_error(response).await;
        if let Ok(value) = HeaderValue::from_str(&request_id) {
            response.headers_mut().insert(REQUEST_ID, value);
        }

        let status = response.status().as_u16();
        let cache = header_str(response.headers(), "x-cache");
        let preserved = header_str(response.headers(), "x-cache-preserved");
        let duration_ms = started.elapsed().as_millis() as u64;

        macro_rules! write {
            ($level:ident) => {
                tracing::$level!(
                    target: ACCESS_LOG,
                    status,
                    cache,
                    preserved,
                    duration_ms,
                    error = error.as_deref(),
                    "request handled"
                )
            };
        }
        match status {
            500.. => write!(error),
            400.. => write!(warn),
            // Probes call these every few seconds.
            _ if health => write!(debug),
            _ => write!(info),
        }
        response
    }
    .instrument(span)
    .await
}

/// Adds the path parameters and the body to the request's logs. Runs after
/// authentication, so unauthorized bodies are never read.
pub async fn log_arguments(req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    // Fails on routes without a match, which have no parameters to log.
    if let Ok(params) = RawPathParams::from_request_parts(&mut parts, &()).await {
        let params: Vec<String> = params
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        if !params.is_empty() {
            Span::current().record("params", params.join(" "));
        }
    }

    let bytes = match to_bytes(body, MAX_BODY).await {
        Ok(bytes) => bytes,
        Err(e) => return body_error(e),
    };
    if !bytes.is_empty() {
        Span::current().record("body", shorten(&bytes));
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

/// Why a request body could not be read.
fn body_error(error: axum::Error) -> Response {
    let too_large = error
        .source()
        .is_some_and(|source| source.is::<LengthLimitError>());
    let (status, message) = if too_large {
        (StatusCode::PAYLOAD_TOO_LARGE, "request body too large")
    } else {
        (StatusCode::BAD_REQUEST, "failed to read request body")
    };
    tracing::warn!(error = %error, "{message}");
    error_response(status, "NONE", message)
}

/// The body of an error response, to log why the request failed.
async fn read_error(response: Response) -> (Response, Option<String>) {
    if response.status().as_u16() < 400 {
        return (response, None);
    }
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, MAX_BODY).await.unwrap_or_default();
    let error = (!bytes.is_empty()).then(|| shorten(&bytes));
    (Response::from_parts(parts, Body::from(bytes)), error)
}

fn shorten(bytes: &Bytes) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .take(MAX_LOGGED)
        .collect()
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// The caller's `X-Request-Id` when usable, else a new one.
fn request_id(headers: &HeaderMap) -> String {
    header_str(headers, REQUEST_ID)
        .filter(|id| {
            (1..=64).contains(&id.len())
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(id: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(REQUEST_ID, HeaderValue::from_str(id).unwrap());
        headers
    }

    #[test]
    fn caller_request_id_is_kept_when_usable() {
        assert_eq!(request_id(&headers("abc-123")), "abc-123");
        assert_ne!(request_id(&headers("a b")), "a b");
        assert_ne!(request_id(&headers(&"a".repeat(65))), "a".repeat(65));
        assert_eq!(request_id(&HeaderMap::new()).len(), 36);
    }

    #[tokio::test]
    async fn only_oversized_bodies_are_too_large() {
        let error = to_bytes(Body::from("abc"), 2).await.unwrap_err();
        assert_eq!(body_error(error).status(), StatusCode::PAYLOAD_TOO_LARGE);
        let error = axum::Error::new(std::io::Error::other("connection reset"));
        assert_eq!(body_error(error).status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn long_bodies_are_cut() {
        let body = Bytes::from("é".repeat(MAX_LOGGED + 10));
        assert_eq!(shorten(&body).chars().count(), MAX_LOGGED);
    }
}
