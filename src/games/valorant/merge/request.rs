// Osthelia — RiotRelay: merge request parsing and IDs
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use axum::response::Response;
use sha2::{Digest, Sha256};

use super::super::matches::{is_merged_id, valid_match_id};
use crate::auth::Platform;
use crate::response::bad_request;

/// Upper bound on source matches per merge, so one call can't fan out into an
/// unbounded burst of Riot API requests.
const MAX_SEGMENTS: usize = 5;

/// One source match contributing its `[start_round, end_round]` rounds
/// (inclusive) to a merge. The caller resolves any overlap between source
/// matches itself by choosing non-overlapping ranges up front, or sets
/// `renumber` to have the segment appended after the previous rounds.
#[derive(Clone, Debug)]
pub struct Segment {
    pub match_id: String,
    pub start_round: i64,
    /// `None` means "up to the match's last round".
    pub end_round: Option<i64>,
    /// Shifts the selected rounds' `roundNum` so the first one lands right
    /// after the highest `roundNum` already merged (for a restarted game whose
    /// numbering does not continue the previous segment).
    pub renumber: bool,
}

/// Parses and validates the
/// `{"segments": [{matchId, startRound, endRound?, renumber?}]}` request body.
#[allow(clippy::result_large_err)]
pub fn parse_segments(body: &serde_json::Value) -> Result<Vec<Segment>, Response> {
    let bad = |msg: String| bad_request(&msg);

    let raw = body
        .get("segments")
        .and_then(|v| v.as_array())
        .ok_or_else(|| bad("expected a \"segments\" array".to_string()))?;

    if raw.len() < 2 {
        return Err(bad(
            "at least 2 segments are required to merge matches".to_string()
        ));
    }
    if raw.len() > MAX_SEGMENTS {
        return Err(bad(format!(
            "at most {MAX_SEGMENTS} segments are allowed per merge"
        )));
    }

    let mut segments = Vec::with_capacity(raw.len());
    for (i, item) in raw.iter().enumerate() {
        let match_id = item
            .get("matchId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| bad(format!("segments[{i}].matchId is required")))?;
        if !valid_match_id(match_id) {
            return Err(bad(format!("segments[{i}].matchId is invalid")));
        }
        if is_merged_id(match_id) {
            return Err(bad(format!(
                "segments[{i}].matchId is itself a merged match and cannot be re-merged"
            )));
        }

        let start_round = item
            .get("startRound")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| bad(format!("segments[{i}].startRound is required")))?;
        let end_round = match item.get("endRound") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => Some(
                v.as_i64()
                    .ok_or_else(|| bad(format!("segments[{i}].endRound is invalid")))?,
            ),
        };
        let renumber = match item.get("renumber") {
            None | Some(serde_json::Value::Null) => false,
            Some(v) => v
                .as_bool()
                .ok_or_else(|| bad(format!("segments[{i}].renumber must be a boolean")))?,
        };

        if start_round < 0 || end_round.is_some_and(|end| end < start_round) {
            return Err(bad(format!("segments[{i}] has an invalid round range")));
        }
        if i == 0 && renumber {
            return Err(bad(
                "segments[0].renumber is not allowed: the first segment has no previous rounds"
                    .to_string(),
            ));
        }

        segments.push(Segment {
            match_id: match_id.to_string(),
            start_round,
            end_round,
            renumber,
        });
    }

    Ok(segments)
}

/// Merged match ID: a SHA-256 of the sorted segment list, shaped like a Riot ID
/// with its first 4 characters replaced by the platform prefix. Renumbered
/// segments depend on their position, so their index is hashed too.
pub fn merged_id(platform: Platform, segments: &[Segment]) -> String {
    let mut parts: Vec<String> = segments
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let end = s.end_round.map_or("end".to_string(), |e| e.to_string());
            let renumber = if s.renumber {
                format!(":r{i}")
            } else {
                String::new()
            };
            format!("{}:{}-{}{}", s.match_id, s.start_round, end, renumber)
        })
        .collect();
    parts.sort();
    let canonical = parts.join("|");

    let digest = Sha256::digest(canonical.as_bytes());
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let full = format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    );
    format!("{}{}", platform.merged_id_prefix(), &full[4..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(letter: &str, start_round: i64, end_round: i64) -> Segment {
        let block = |len| letter.repeat(len);
        Segment {
            match_id: [block(8), block(4), block(4), block(4), block(12)].join("-"),
            start_round,
            end_round: Some(end_round),
            renumber: false,
        }
    }

    #[test]
    fn merged_id_is_order_independent_and_stable() {
        let a = segment("a", 0, 3);
        let b = segment("b", 4, 20);
        let id = merged_id(Platform::Gcs, &[a.clone(), b.clone()]);

        // Existing merges must keep their ID.
        assert_eq!(id, "GCS-cf42-6eae-b17b-12f2-65b16644150f");
        assert_eq!(id, merged_id(Platform::Gcs, &[b, a]));
        assert!(valid_match_id(&id));
    }

    #[test]
    fn each_platform_has_its_own_prefix() {
        let segments = [segment("a", 0, 3), segment("b", 4, 20)];
        let gcs = merged_id(Platform::Gcs, &segments);
        let playora = merged_id(Platform::Playora, &segments);

        assert_eq!(playora, gcs.replace("GCS-", "PLA-"));
        assert!(is_merged_id(&gcs) && is_merged_id(&playora));
    }

    #[test]
    fn merged_matches_cannot_be_merged_again() {
        let body = serde_json::json!({ "segments": [
            { "matchId": "PLA-cf42", "startRound": 0 },
            { "matchId": "abc", "startRound": 4 },
        ]});
        assert!(parse_segments(&body).is_err());
    }
}
