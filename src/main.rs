// Osthelia — RiotRelay: server entry point
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

//! Caching relay in front of the Riot match APIs (Valorant and League): serves
//! matches from the PostgreSQL cache when available, fetches and stores them
//! otherwise (Riot only keeps them for a few months).

mod access_log;
mod app;
mod auth;
mod cache;
mod config;
mod db;
mod game;
mod games;
mod health;
mod response;
mod riot;
mod sentry_logs;
mod telemetry;

use std::net::SocketAddr;
use std::sync::Arc;

fn main() {
    dotenvy::dotenv().ok();
    // Sentry starts before the runtime so every thread reports to it.
    let sentry = telemetry::init_sentry();
    telemetry::init_logs();
    tracing::info!(sentry = sentry.is_enabled(), "starting");

    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to start the async runtime")
        .block_on(serve());
}

async fn serve() {
    let config = config::Config::from_env().unwrap_or_else(|e| panic!("{e}"));
    let bind_addr = config.bind_addr.clone();
    let state = Arc::new(app::AppState::connect(config).await);

    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .unwrap_or_else(|e| panic!("failed to bind {bind_addr}: {e}"));
    tracing::info!("listening on http://{bind_addr}");
    let app = app::router(state).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
    tracing::info!("stopped");
}

/// Resolves on Ctrl+C or, on Unix, SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to listen for Ctrl+C");
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        signal(SignalKind::terminate())
            .expect("failed to listen for SIGTERM")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
