// Osthelia — RiotRelay: cache databases
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::task::JoinHandle;

use crate::config::Config;
use crate::game::Game;

/// Longest the server waits for the tables before serving without them.
const STARTUP_WAIT: Duration = Duration::from_secs(5);
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(1);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);

/// One game's cache database.
pub struct GameDatabase {
    pub pool: PgPool,
    /// Set once the game's tables have been created.
    pub schema_ready: Arc<AtomicBool>,
}

/// Opens the Valorant and League pools (shared when both use the same URL) and
/// creates each game's tables. An unavailable database does not stop the relay:
/// its tables are retried in the background while the other game is served.
/// Panics on an invalid database URL.
pub async fn connect(config: &Config) -> (GameDatabase, GameDatabase) {
    let val_pool = open(&config.val.database_url, Game::Val);
    let lol_pool = if config.lol.database_url == config.val.database_url {
        val_pool.clone()
    } else {
        open(&config.lol.database_url, Game::Lol)
    };

    let (val, val_task) = prepare(val_pool, Game::Val);
    let (lol, lol_task) = prepare(lol_pool, Game::Lol);
    // On timeout the tasks keep running: dropping their handles detaches them.
    let both = async { tokio::join!(val_task, lol_task) };
    let _ = tokio::time::timeout(STARTUP_WAIT, both).await;
    (val, lol)
}

/// A pool which only connects when first used.
fn open(url: &str, game: Game) -> PgPool {
    PgPoolOptions::new()
        .connect_lazy(url)
        .unwrap_or_else(|e| panic!("invalid {} database url: {e}", game.prefix()))
}

/// Starts creating the game's tables, retrying until it succeeds.
fn prepare(pool: PgPool, game: Game) -> (GameDatabase, JoinHandle<()>) {
    let schema_ready = Arc::new(AtomicBool::new(false));
    let database = GameDatabase {
        pool: pool.clone(),
        schema_ready: schema_ready.clone(),
    };
    let task = tokio::spawn(async move {
        let mut delay = FIRST_RETRY_DELAY;
        let mut failed = false;
        while let Err(e) = sqlx::raw_sql(game.schema()).execute(&pool).await {
            // One error event, then warnings while the outage lasts.
            if failed {
                tracing::warn!(game = game.prefix(), error = %e, "failed to create tables");
            } else {
                tracing::error!(game = game.prefix(), error = %e, "failed to create tables");
                failed = true;
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(MAX_RETRY_DELAY);
        }
        schema_ready.store(true, Ordering::Relaxed);
        tracing::info!(game = game.prefix(), "database ready");
    });
    (database, task)
}
