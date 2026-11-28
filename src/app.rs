// Osthelia — RiotRelay: shared state and router
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use axum::{Router, body::Body, extract::Request, middleware, routing::get};
use sentry::integrations::tower::{NewSentryLayer, SentryHttpLayer};
use sqlx::postgres::PgPool;
use tower_http::catch_panic::CatchPanicLayer;

use crate::access_log::{log_arguments, log_request};
use crate::auth::{PlatformKey, require_auth};
use crate::config::Config;
use crate::game::Game;
use crate::{db, games, health};

pub struct AppState {
    pub http: reqwest::Client,
    pub platform_keys: Vec<PlatformKey>,
    val: GameContext,
    lol: GameContext,
}

/// What one game uses: its cache database and its Riot API key.
pub struct GameContext {
    pub db: PgPool,
    /// Set once the game's tables have been created.
    pub schema_ready: Arc<AtomicBool>,
    pub api_key: Option<String>,
}

impl AppState {
    pub async fn connect(config: Config) -> Self {
        let (val_db, lol_db) = db::connect(&config).await;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("failed to build HTTP client");

        let platforms: Vec<_> = config
            .platform_keys
            .iter()
            .map(|k| k.platform.id())
            .collect();
        tracing::info!(
            ?platforms,
            val_api_key = config.val.api_key.is_some(),
            lol_api_key = config.lol.api_key.is_some(),
            separate_databases = config.val.database_url != config.lol.database_url,
            "configuration loaded"
        );

        AppState {
            http,
            platform_keys: config.platform_keys,
            val: GameContext {
                db: val_db.pool,
                schema_ready: val_db.schema_ready,
                api_key: config.val.api_key,
            },
            lol: GameContext {
                db: lol_db.pool,
                schema_ready: lol_db.schema_ready,
                api_key: config.lol.api_key,
            },
        }
    }

    pub fn game(&self, game: Game) -> &GameContext {
        match game {
            Game::Val => &self.val,
            Game::Lol => &self.lol,
        }
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .nest("/val", games::valorant::routes())
        .nest("/lol", games::lol::routes())
        // Unprefixed Valorant routes, kept for existing callers.
        .merge(games::valorant::routes())
        // Each layer wraps everything declared above it.
        .layer(middleware::from_fn(log_arguments))
        .layer(middleware::from_fn_with_state(state.clone(), require_auth))
        .route("/health", get(health::general))
        .route("/health/{game}", get(health::game))
        .layer(CatchPanicLayer::new())
        .layer(middleware::from_fn(log_request))
        .layer(SentryHttpLayer::new().enable_transaction())
        .layer(NewSentryLayer::<Request<Body>>::new_from_top())
        .with_state(state)
}
