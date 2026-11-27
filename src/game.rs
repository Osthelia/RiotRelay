// Osthelia — RiotRelay: supported games
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Game {
    Val,
    Lol,
}

impl Game {
    pub const ALL: [Game; 2] = [Game::Val, Game::Lol];

    /// Prefix of the game's routes, tables and environment variables.
    pub fn prefix(self) -> &'static str {
        match self {
            Game::Val => "val",
            Game::Lol => "lol",
        }
    }

    /// Error code returned when the game has no Riot API key.
    pub fn not_configured_error(self) -> &'static str {
        match self {
            Game::Val => "valorant_not_configured",
            Game::Lol => "league_not_configured",
        }
    }

    /// Tables of the game, created at startup in its database.
    pub fn schema(self) -> &'static str {
        match self {
            Game::Val => include_str!("../sql/val.sql"),
            Game::Lol => include_str!("../sql/lol.sql"),
        }
    }
}
