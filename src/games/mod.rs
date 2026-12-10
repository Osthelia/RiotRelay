// Osthelia — RiotRelay: one module per game
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

pub mod lol;
pub mod valorant;

use serde_json::Value;

/// Riot PUUIDs are 78 characters of `A-Za-z0-9_-`.
pub(crate) fn valid_puuid(puuid: &str) -> bool {
    (1..=100).contains(&puuid.len())
        && puuid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn valid_riot_id(game_name: &str, tag_line: &str) -> bool {
    (3..=16).contains(&game_name.chars().count())
        // Control characters are refused by PostgreSQL (NUL) or stripped from
        // URLs (tab, newlines), which would let `..` through.
        && !game_name.contains(|c: char| c == '#' || c == '/' || c.is_control())
        && (3..=5).contains(&tag_line.chars().count())
        && tag_line.chars().all(char::is_alphanumeric)
}

pub(crate) fn valid_account_body(body: &str) -> bool {
    serde_json::from_str::<Value>(body)
        .is_ok_and(|value| value.get("puuid").is_some_and(Value::is_string))
}
