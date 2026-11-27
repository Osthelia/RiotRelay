// Osthelia — RiotRelay: round level merge of match bodies
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::collections::{HashMap, HashSet};

use axum::{http::StatusCode, response::Response};
use serde_json::json;

use super::request::Segment;
use crate::response::{error_response, json_response};

pub struct Merged {
    /// The merged match, in Riot's match format.
    pub body: serde_json::Value,
    /// The rounds it is made of, ordered by final round number.
    pub rounds: Vec<SourceRound>,
}

pub struct SourceRound {
    pub match_id: String,
    /// Round number in the source match.
    pub source_num: i64,
    /// Round number in the merged match.
    pub round_num: i64,
}

/// Builds the merged match body out of the per-segment round ranges.
///
/// `roundResults` are taken verbatim from their source match, selected by
/// `[startRound, endRound]` (open-ended if `endRound` is absent, renumbered
/// after the previous rounds if `renumber` is set) and concatenated in
/// segment order; a `roundNum`
/// claimed by more than one segment is rejected as a conflict rather than
/// silently picking one. Per-player `score`/`kills`/`deaths`/`assists` are
/// then recomputed by summing the merged rounds' `playerStats`, so they stay
/// consistent with whatever rounds actually made it into the merge —
/// `playtimeMillis`/`abilityCasts` are summed across the distinct source
/// matches directly since they have no round-level breakdown. Everything else
/// (`matchInfo`, per-player identity fields, `teams[].won`, `coaches`) is
/// taken from the last segment, treated as the match's final state, falling
/// back to the first segment for anything missing there.
#[allow(clippy::result_large_err)]
pub fn merge(sources: &[(Segment, serde_json::Value)], new_id: &str) -> Result<Merged, Response> {
    let mut merged_rounds: Vec<serde_json::Value> = Vec::new();
    // Final round number to its source match and original round number.
    let mut round_owner: HashMap<i64, (String, i64)> = HashMap::new();

    let mut max_round_num: i64 = -1;

    for (seg, value) in sources {
        // Set by the first selected round of a renumbered segment, which is
        // not necessarily `start_round` if that round is missing.
        let mut renumber_shift: Option<i64> = None;
        let rounds = value
            .get("roundResults")
            .and_then(|v| v.as_array())
            .ok_or_else(|| bad_source(&format!("match {} has no roundResults", seg.match_id)))?;

        for round in rounds {
            let round_num = round
                .get("roundNum")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| {
                    bad_source(&format!(
                        "match {} has a round without roundNum",
                        seg.match_id
                    ))
                })?;

            if round_num < seg.start_round || seg.end_round.is_some_and(|end| round_num > end) {
                continue;
            }

            let mut round = round.clone();
            let source_num = round_num;
            let round_num = if seg.renumber {
                let shift = *renumber_shift.get_or_insert(max_round_num + 1 - round_num);
                let shifted = round_num + shift;
                if let Some(obj) = round.as_object_mut() {
                    obj.insert("roundNum".to_string(), json!(shifted));
                }
                shifted
            } else {
                round_num
            };
            max_round_num = max_round_num.max(round_num);

            if let Some((prev_match, _)) = round_owner.get(&round_num) {
                return Err(json_response(
                    StatusCode::CONFLICT,
                    "NONE",
                    json!({
                        "error": "overlapping round between segments",
                        "roundNum": round_num,
                        "matches": [prev_match, &seg.match_id],
                    })
                    .to_string(),
                ));
            }
            round_owner.insert(round_num, (seg.match_id.clone(), source_num));
            merged_rounds.push(round);
        }
    }

    if merged_rounds.is_empty() {
        return Err(json_response(
            StatusCode::BAD_REQUEST,
            "NONE",
            json!({ "error": "no rounds found within the requested ranges" }).to_string(),
        ));
    }

    merged_rounds.sort_by_key(|r| r.get("roundNum").and_then(|v| v.as_i64()).unwrap_or(0));
    let rounds_played = merged_rounds.len() as i64;

    let (_, first_value) = sources.first().expect("at least 2 segments");
    let (_, last_value) = sources.last().expect("at least 2 segments");

    // matchInfo: last segment's snapshot (closest to the finished game),
    // pointed at the new ID and the true (earliest) game start time.
    let mut match_info = last_value
        .get("matchInfo")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = match_info.as_object_mut() {
        obj.insert("matchId".to_string(), json!(new_id));
        if let Some(start) = first_value.pointer("/matchInfo/gameStartMillis") {
            obj.insert("gameStartMillis".to_string(), start.clone());
        }
    }

    // Recompute per-round-derived stats from the merged rounds.
    let mut kills: HashMap<String, i64> = HashMap::new();
    let mut deaths: HashMap<String, i64> = HashMap::new();
    let mut assists: HashMap<String, i64> = HashMap::new();
    let mut score: HashMap<String, i64> = HashMap::new();

    for round in &merged_rounds {
        let Some(player_stats) = round.get("playerStats").and_then(|v| v.as_array()) else {
            continue;
        };
        for ps in player_stats {
            let Some(subject) = ps.get("puuid").and_then(|v| v.as_str()) else {
                continue;
            };
            *score.entry(subject.to_string()).or_insert(0) +=
                ps.get("score").and_then(|v| v.as_i64()).unwrap_or(0);

            let Some(kill_list) = ps.get("kills").and_then(|v| v.as_array()) else {
                continue;
            };
            for k in kill_list {
                if let Some(killer) = k.get("killer").and_then(|v| v.as_str()) {
                    *kills.entry(killer.to_string()).or_insert(0) += 1;
                }
                if let Some(victim) = k.get("victim").and_then(|v| v.as_str()) {
                    *deaths.entry(victim.to_string()).or_insert(0) += 1;
                }
                if let Some(assistants) = k.get("assistants").and_then(|v| v.as_array()) {
                    for a in assistants.iter().filter_map(|a| a.as_str()) {
                        *assists.entry(a.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }
    }

    // playtimeMillis / abilityCasts aren't round-scoped: sum them across
    // every source match's snapshot for that player instead.
    let mut playtime: HashMap<String, i64> = HashMap::new();
    let mut ability_casts: HashMap<String, serde_json::Map<String, serde_json::Value>> =
        HashMap::new();

    // Segments may share a source match, whose totals only count once.
    let mut counted: HashSet<&str> = HashSet::new();

    for (seg, value) in sources {
        if !counted.insert(&seg.match_id) {
            continue;
        }
        let Some(players) = value.get("players").and_then(|v| v.as_array()) else {
            continue;
        };
        for p in players {
            let Some(subject) = p.get("puuid").and_then(|v| v.as_str()) else {
                continue;
            };
            if let Some(pt) = p.pointer("/stats/playtimeMillis").and_then(|v| v.as_i64()) {
                *playtime.entry(subject.to_string()).or_insert(0) += pt;
            }
            if let Some(casts) = p.pointer("/stats/abilityCasts").and_then(|v| v.as_object()) {
                let entry = ability_casts.entry(subject.to_string()).or_default();
                for (k, v) in casts {
                    let add = v.as_i64().unwrap_or(0);
                    let cur = entry.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
                    entry.insert(k.clone(), json!(cur + add));
                }
            }
        }
    }

    // Walk segments last-to-first so a player's most recent snapshot wins on
    // conflict, while still including players who only ever appear in a
    // middle segment (e.g. a 3+ segment merge where someone sits out the
    // final part of the match).
    let mut merged_players: Vec<serde_json::Value> = Vec::new();
    let mut seen_subjects: HashSet<String> = HashSet::new();

    for (_, value) in sources.iter().rev() {
        let Some(players) = value.get("players").and_then(|v| v.as_array()) else {
            continue;
        };
        for p in players {
            let Some(subject) = p.get("puuid").and_then(|v| v.as_str()).map(str::to_string) else {
                continue;
            };
            if !seen_subjects.insert(subject.clone()) {
                continue;
            }

            let mut player = p.clone();
            if let Some(stats) = player.get_mut("stats").and_then(|v| v.as_object_mut()) {
                stats.insert(
                    "score".to_string(),
                    json!(score.get(&subject).copied().unwrap_or(0)),
                );
                stats.insert(
                    "kills".to_string(),
                    json!(kills.get(&subject).copied().unwrap_or(0)),
                );
                stats.insert(
                    "deaths".to_string(),
                    json!(deaths.get(&subject).copied().unwrap_or(0)),
                );
                stats.insert(
                    "assists".to_string(),
                    json!(assists.get(&subject).copied().unwrap_or(0)),
                );
                stats.insert("roundsPlayed".to_string(), json!(rounds_played));
                if let Some(pt) = playtime.get(&subject) {
                    stats.insert("playtimeMillis".to_string(), json!(pt));
                }
                if let Some(casts) = ability_casts.get(&subject) {
                    stats.insert("abilityCasts".to_string(), json!(casts));
                }
            }
            merged_players.push(player);
        }
    }

    // teams: roundsPlayed/roundsWon recomputed from the merged rounds;
    // `won` stays whatever the last segment (the finished game) says.
    let mut rounds_won: HashMap<String, i64> = HashMap::new();
    for round in &merged_rounds {
        if let Some(wt) = round.get("winningTeam").and_then(|v| v.as_str())
            && !wt.is_empty()
        {
            *rounds_won.entry(wt.to_string()).or_insert(0) += 1;
        }
    }

    let last_teams = last_value
        .get("teams")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let merged_teams: Vec<serde_json::Value> = last_teams
        .into_iter()
        .map(|mut team| {
            if let Some(obj) = team.as_object_mut() {
                let team_id = obj
                    .get("teamId")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                obj.insert("roundsPlayed".to_string(), json!(rounds_played));
                obj.insert(
                    "roundsWon".to_string(),
                    json!(rounds_won.get(&team_id).copied().unwrap_or(0)),
                );
            }
            team
        })
        .collect();

    let coaches = last_value
        .get("coaches")
        .filter(|v| !v.is_null())
        .or_else(|| first_value.get("coaches"))
        .cloned()
        .unwrap_or_else(|| json!([]));

    let body = json!({
        "matchInfo": match_info,
        "players": merged_players,
        "coaches": coaches,
        "teams": merged_teams,
        "roundResults": merged_rounds,
    });

    let mut rounds: Vec<SourceRound> = round_owner
        .into_iter()
        .map(|(round_num, (match_id, source_num))| SourceRound {
            match_id,
            source_num,
            round_num,
        })
        .collect();
    rounds.sort_by_key(|r| r.round_num);

    Ok(Merged { body, rounds })
}

pub fn bad_source(msg: &str) -> Response {
    tracing::error!(reason = msg, "unusable merge source");
    error_response(StatusCode::BAD_GATEWAY, "ERROR", msg)
}

#[cfg(test)]
mod tests {
    use super::super::request::merged_id;
    use super::*;
    use crate::auth::Platform;

    /// Minimal match-v1 fixture shaped like a real Riot response: `puuid`
    /// (not `subject`) on players/round playerStats/kills, and no `bots`
    /// field at all (matches what the live API actually returns).
    fn fixture(match_id: &str, rounds: serde_json::Value) -> serde_json::Value {
        json!({
            "matchInfo": {
                "matchId": match_id,
                "mapId": "/Game/Maps/Ascent/Ascent",
                "gameVersion": "release-13.00",
                "gameLengthMillis": 100000,
                "region": "ap",
                "gameStartMillis": 1_000_000,
                "provisioningFlowId": "Matchmaking",
                "isCompleted": true,
                "customGameName": "",
                "queueId": "competitive",
                "gameMode": "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C",
                "isRanked": true,
                "seasonId": "season-1",
                "premierMatchInfo": {}
            },
            "players": [
                {
                    "puuid": "p1",
                    "gameName": "Alice",
                    "tagLine": "EUW",
                    "teamId": "Red",
                    "partyId": "party-1",
                    "characterId": "char-1",
                    "stats": {
                        "score": 999,
                        "roundsPlayed": 999,
                        "kills": 999,
                        "deaths": 999,
                        "assists": 999,
                        "playtimeMillis": 50000,
                        "abilityCasts": { "grenadeCasts": 1, "ability1Casts": 2, "ability2Casts": 3, "ultimateCasts": 0 }
                    },
                    "competitiveTier": 10,
                    "isObserver": false,
                    "playerCard": "card-1",
                    "playerTitle": "title-1",
                    "accountLevel": 100
                },
                {
                    "puuid": "p2",
                    "gameName": "Bob",
                    "tagLine": "EUW",
                    "teamId": "Blue",
                    "partyId": "party-2",
                    "characterId": "char-2",
                    "stats": {
                        "score": 999,
                        "roundsPlayed": 999,
                        "kills": 999,
                        "deaths": 999,
                        "assists": 999,
                        "playtimeMillis": 50000,
                        "abilityCasts": { "grenadeCasts": 1, "ability1Casts": 2, "ability2Casts": 3, "ultimateCasts": 0 }
                    },
                    "competitiveTier": 10,
                    "isObserver": false,
                    "playerCard": "card-2",
                    "playerTitle": "title-2",
                    "accountLevel": 100
                }
            ],
            "coaches": [],
            "teams": [
                { "teamId": "Red", "won": true, "roundsPlayed": 999, "roundsWon": 999, "numPoints": 999 },
                { "teamId": "Blue", "won": false, "roundsPlayed": 999, "roundsWon": 999, "numPoints": 999 }
            ],
            "roundResults": rounds
        })
    }

    fn round(num: i64, winner: &str, killer: &str) -> serde_json::Value {
        json!({
            "roundNum": num,
            "roundResult": "Elimination",
            "roundCeremony": "",
            "winningTeam": winner,
            "bombPlanter": "",
            "bombDefuser": "",
            "plantRoundTime": 0,
            "plantPlayerLocations": null,
            "plantLocation": {},
            "plantSite": "",
            "defuseRoundTime": 0,
            "defusePlayerLocations": null,
            "defuseLocation": {},
            "playerStats": [
                {
                    "puuid": "p1",
                    "kills": if killer == "p1" { json!([{ "timeSinceGameStartMillis": 0, "timeSinceRoundStartMillis": 0, "killer": "p1", "victim": "p2", "victimLocation": {}, "assistants": [], "playerLocations": [] }]) } else { json!([]) },
                    "damage": [],
                    "score": 100,
                    "economy": {},
                    "ability": {}
                },
                {
                    "puuid": "p2",
                    "kills": if killer == "p2" { json!([{ "timeSinceGameStartMillis": 0, "timeSinceRoundStartMillis": 0, "killer": "p2", "victim": "p1", "victimLocation": {}, "assistants": [], "playerLocations": [] }]) } else { json!([]) },
                    "damage": [],
                    "score": 50,
                    "economy": {},
                    "ability": {}
                }
            ],
            "roundResultCode": ""
        })
    }

    #[test]
    fn merges_round_ranges_from_two_source_matches() {
        let match_a = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        let match_b = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

        let value_a = fixture(
            match_a,
            json!([round(0, "Red", "p1"), round(1, "Blue", "p2")]),
        );
        let value_b = fixture(
            match_b,
            json!([round(2, "Red", "p1"), round(3, "Blue", "p2")]),
        );

        let sources = vec![
            (
                Segment {
                    match_id: match_a.to_string(),
                    start_round: 0,
                    end_round: Some(1),
                    renumber: false,
                },
                value_a,
            ),
            (
                Segment {
                    match_id: match_b.to_string(),
                    start_round: 2,
                    end_round: Some(3),
                    renumber: false,
                },
                value_b,
            ),
        ];

        let new_id = merged_id(
            Platform::Gcs,
            sources
                .iter()
                .map(|(s, _)| s)
                .cloned()
                .collect::<Vec<_>>()
                .as_slice(),
        );
        assert!(new_id.starts_with("GCS-"));

        let merged = merge(&sources, &new_id).expect("merge should succeed").body;

        assert_eq!(merged["matchInfo"]["matchId"], json!(new_id));
        assert_eq!(merged["roundResults"].as_array().unwrap().len(), 4);

        let players = merged["players"]
            .as_array()
            .expect("players must be an array");
        assert_eq!(
            players.len(),
            2,
            "both players from the source matches must survive the merge"
        );

        let p1 = players
            .iter()
            .find(|p| p["puuid"] == "p1")
            .expect("p1 must be present");
        assert_eq!(p1["stats"]["kills"], json!(2));
        assert_eq!(p1["stats"]["deaths"], json!(2));
        assert_eq!(p1["stats"]["score"], json!(400));
        assert_eq!(p1["stats"]["roundsPlayed"], json!(4));
        assert_eq!(p1["stats"]["playtimeMillis"], json!(100000));

        assert!(
            merged.get("bots").is_none(),
            "the real API has no bots field, so merged output must not invent one"
        );
    }

    #[test]
    fn counts_a_source_used_by_two_segments_once() {
        let value_a = fixture("a", json!([round(0, "Red", "p1"), round(2, "Red", "p1")]));
        let value_b = fixture("b", json!([round(1, "Blue", "p2")]));
        let source = |match_id: &str, num, value: &serde_json::Value| {
            let segment = Segment {
                match_id: match_id.to_string(),
                start_round: num,
                end_round: Some(num),
                renumber: false,
            };
            (segment, value.clone())
        };
        let sources = [
            source("a", 0, &value_a),
            source("b", 1, &value_b),
            source("a", 2, &value_a),
        ];

        let Ok(merged) = merge(&sources, "GCS-test") else {
            panic!("merge should succeed");
        };

        let stats = &merged.body["players"][0]["stats"];
        assert_eq!(stats["playtimeMillis"], json!(100000));
        assert_eq!(stats["abilityCasts"]["ability1Casts"], json!(4));
    }

    #[test]
    fn rejects_overlapping_round_numbers_between_segments() {
        let match_a = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        let match_b = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

        let value_a = fixture(match_a, json!([round(0, "Red", "p1")]));
        let value_b = fixture(match_b, json!([round(0, "Blue", "p2")]));

        let sources = vec![
            (
                Segment {
                    match_id: match_a.to_string(),
                    start_round: 0,
                    end_round: Some(0),
                    renumber: false,
                },
                value_a,
            ),
            (
                Segment {
                    match_id: match_b.to_string(),
                    start_round: 0,
                    end_round: Some(0),
                    renumber: false,
                },
                value_b,
            ),
        ];

        let new_id = merged_id(
            Platform::Gcs,
            sources
                .iter()
                .map(|(s, _)| s)
                .cloned()
                .collect::<Vec<_>>()
                .as_slice(),
        );
        let Err(err) = merge(&sources, &new_id) else {
            panic!("overlapping roundNum must be rejected");
        };
        assert_eq!(err.status(), StatusCode::CONFLICT);
    }

    #[test]
    fn renumbers_a_segment_after_the_previous_rounds_with_open_end() {
        let match_a = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        let match_b = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

        let value_a = fixture(
            match_a,
            json!([
                round(0, "Red", "p1"),
                round(1, "Blue", "p2"),
                round(2, "Red", "p1")
            ]),
        );
        let value_b = fixture(
            match_b,
            json!([
                round(0, "Red", "p1"),
                round(1, "Blue", "p2"),
                round(2, "Red", "p1"),
                round(3, "Blue", "p2")
            ]),
        );

        let sources = vec![
            (
                Segment {
                    match_id: match_a.to_string(),
                    start_round: 0,
                    end_round: Some(2),
                    renumber: false,
                },
                value_a,
            ),
            (
                Segment {
                    match_id: match_b.to_string(),
                    start_round: 1,
                    end_round: None,
                    renumber: true,
                },
                value_b,
            ),
        ];

        let segments: Vec<_> = sources.iter().map(|(s, _)| s.clone()).collect();
        let new_id = merged_id(Platform::Gcs, &segments);
        let merged = merge(&sources, &new_id).expect("renumbered merge should succeed");
        assert_eq!(merged.rounds[3].source_num, 1);
        let merged = merged.body;

        let nums: Vec<i64> = merged["roundResults"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["roundNum"].as_i64().unwrap())
            .collect();
        assert_eq!(nums, vec![0, 1, 2, 3, 4, 5]);
    }
}
