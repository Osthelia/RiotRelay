// Osthelia — RiotRelay: calling platforms and authentication
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::Response,
};
use subtle::ConstantTimeEq;

use crate::app::AppState;
use crate::response::error_response;

/// A service allowed to call the relay, identified by its auth key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Gcs,
    Playora,
}

impl Platform {
    pub const ALL: [Platform; 2] = [Platform::Gcs, Platform::Playora];

    pub fn id(self) -> &'static str {
        match self {
            Platform::Gcs => "gcs",
            Platform::Playora => "playora",
        }
    }

    pub fn key_var(self) -> &'static str {
        match self {
            Platform::Gcs => "GCS_AUTH_KEY",
            Platform::Playora => "PLAYORA_AUTH_KEY",
        }
    }

    /// Older variable name still read when `key_var` is unset.
    pub fn legacy_key_var(self) -> Option<&'static str> {
        match self {
            Platform::Gcs => Some("AUTH_KEY"),
            Platform::Playora => None,
        }
    }

    /// Prefix of the match IDs this platform creates by merging.
    pub fn merged_id_prefix(self) -> &'static str {
        match self {
            Platform::Gcs => "GCS-",
            Platform::Playora => "PLA-",
        }
    }
}

#[derive(Debug)]
pub struct PlatformKey {
    pub platform: Platform,
    pub key: String,
}

/// The platform owning the credential, given bare or as `Bearer <key>`.
fn authenticate(keys: &[PlatformKey], header: &str) -> Option<Platform> {
    let credential = header.strip_prefix("Bearer ").unwrap_or(header).as_bytes();
    // Every key is compared so timing does not reveal which platform matched.
    keys.iter().fold(None, |found, entry| {
        if bool::from(credential.ct_eq(entry.key.as_bytes())) {
            Some(entry.platform)
        } else {
            found
        }
    })
}

/// Rejects unknown credentials and exposes the caller's `Platform` to handlers.
pub async fn require_auth(
    State(state): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    let platform = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| authenticate(&state.platform_keys, v));

    let Some(platform) = platform else {
        return error_response(StatusCode::UNAUTHORIZED, "NONE", "unauthorized");
    };
    tracing::Span::current().record("platform", platform.id());
    sentry::configure_scope(|scope| scope.set_tag("platform", platform.id()));
    req.extensions_mut().insert(platform);
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_selects_the_platform() {
        let keys = [
            PlatformKey {
                platform: Platform::Gcs,
                key: "gcs-key".to_string(),
            },
            PlatformKey {
                platform: Platform::Playora,
                key: "playora-key".to_string(),
            },
        ];
        assert_eq!(authenticate(&keys, "gcs-key"), Some(Platform::Gcs));
        assert_eq!(
            authenticate(&keys, "Bearer playora-key"),
            Some(Platform::Playora)
        );
        assert_eq!(authenticate(&keys, "gcs-ke"), None);
        assert_eq!(authenticate(&keys, ""), None);
    }
}
