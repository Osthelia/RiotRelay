// Osthelia — RiotRelay: environment configuration
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use crate::auth::{Platform, PlatformKey};
use crate::game::Game;

#[derive(Debug)]
pub struct Config {
    pub bind_addr: String,
    pub platform_keys: Vec<PlatformKey>,
    pub val: GameConfig,
    pub lol: GameConfig,
}

#[derive(Debug)]
pub struct GameConfig {
    /// `None` leaves the game readable from cache only.
    pub api_key: Option<String>,
    pub database_url: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_vars(|name| std::env::var(name).ok())
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        // A blank value counts as unset, so an empty key never authorizes anyone.
        let var = |name: &str| var(name).filter(|value| !value.trim().is_empty());

        let mut platform_keys: Vec<PlatformKey> = Vec::new();
        for platform in Platform::ALL {
            let key = var(platform.key_var()).or_else(|| platform.legacy_key_var().and_then(var));
            let Some(key) = key else {
                continue;
            };
            if platform_keys.iter().any(|other| other.key == key) {
                return Err("each platform needs its own auth key".to_string());
            }
            platform_keys.push(PlatformKey { platform, key });
        }
        if platform_keys.is_empty() {
            return Err("GCS_AUTH_KEY or PLAYORA_AUTH_KEY must be set".to_string());
        }

        // Per game values override the shared ones.
        let game = |game: Game| -> Result<GameConfig, String> {
            let prefix = game.prefix().to_ascii_uppercase();
            let url_var = format!("{prefix}_DATABASE_URL");
            Ok(GameConfig {
                api_key: var(&format!("{prefix}_RIOT_API_KEY")).or_else(|| var("RIOT_API_KEY")),
                database_url: var(&url_var)
                    .or_else(|| var("DATABASE_URL"))
                    .ok_or_else(|| format!("DATABASE_URL or {url_var} must be set"))?,
            })
        };
        let val = game(Game::Val)?;
        let lol = game(Game::Lol)?;
        if val.api_key.is_none() && lol.api_key.is_none() {
            return Err("RIOT_API_KEY, VAL_RIOT_API_KEY or LOL_RIOT_API_KEY must be set".into());
        }

        Ok(Config {
            bind_addr: var("BIND_ADDR").unwrap_or_else(|| "0.0.0.0:3000".to_string()),
            platform_keys,
            val,
            lol,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(vars: &[(&str, &str)]) -> Result<Config, String> {
        Config::from_vars(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    const BASE: [(&str, &str); 3] = [
        ("AUTH_KEY", "auth"),
        ("RIOT_API_KEY", "riot"),
        ("DATABASE_URL", "postgres://main"),
    ];

    #[test]
    fn shared_values_apply_to_every_game() {
        let config = config(&BASE).unwrap();
        for game in [&config.val, &config.lol] {
            assert_eq!(game.api_key.as_deref(), Some("riot"));
            assert_eq!(game.database_url, "postgres://main");
        }
    }

    #[test]
    fn game_values_override_shared_ones() {
        let mut vars = BASE.to_vec();
        vars.push(("LOL_RIOT_API_KEY", "riot-lol"));
        vars.push(("LOL_DATABASE_URL", "postgres://lol"));
        let config = config(&vars).unwrap();
        assert_eq!(config.lol.api_key.as_deref(), Some("riot-lol"));
        assert_eq!(config.lol.database_url, "postgres://lol");
        assert_eq!(config.val.api_key.as_deref(), Some("riot"));
        assert_eq!(config.val.database_url, "postgres://main");
    }

    #[test]
    fn shared_values_are_optional_when_each_game_has_its_own() {
        let config = config(&[
            ("PLAYORA_AUTH_KEY", "auth"),
            ("VAL_RIOT_API_KEY", "riot-val"),
            ("VAL_DATABASE_URL", "postgres://val"),
            ("LOL_DATABASE_URL", "postgres://lol"),
        ])
        .unwrap();
        assert_eq!(config.val.api_key.as_deref(), Some("riot-val"));
        assert_eq!(config.lol.api_key, None);
    }

    #[test]
    fn missing_values_are_rejected() {
        for missing in ["AUTH_KEY", "RIOT_API_KEY", "DATABASE_URL"] {
            let vars: Vec<_> = BASE.into_iter().filter(|(k, _)| *k != missing).collect();
            assert!(config(&vars).is_err(), "{missing} should be required");
        }
    }

    #[test]
    fn blank_auth_key_is_not_a_key() {
        let mut vars = BASE.to_vec();
        vars[0] = ("AUTH_KEY", " ");
        assert!(config(&vars).is_err());
    }

    #[test]
    fn platform_keys_replace_the_legacy_one_and_must_differ() {
        let mut vars = BASE.to_vec();
        vars.push(("GCS_AUTH_KEY", "gcs"));
        vars.push(("PLAYORA_AUTH_KEY", "playora"));
        let keys = config(&vars).unwrap().platform_keys;
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].key, "gcs");

        let mut vars = BASE.to_vec();
        vars.push(("PLAYORA_AUTH_KEY", "auth"));
        assert!(config(&vars).is_err());
    }
}
