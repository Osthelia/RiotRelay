// Osthelia — RiotRelay: merged match storage
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

//! A merged match keeps its parameters in `extra`, with a fingerprint of what
//! it is made of, so the same merge is never stored twice.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::postgres::PgPool;

use super::request::{self, Segment};
use super::rounds::{Merged, SourceRound};
use crate::auth::Platform;

/// Identifies the merge result rather than how it was requested: an open
/// `endRound` and the equivalent explicit one give the same fingerprint.
fn fingerprint(segments: &[Segment], rounds: &[SourceRound]) -> String {
    let mut sources: Vec<&str> = segments.iter().map(|s| s.match_id.as_str()).collect();
    sources.sort_unstable();
    sources.dedup();
    let rounds: Vec<_> = rounds
        .iter()
        .map(|r| (&r.match_id, r.source_num, r.round_num))
        .collect();

    Sha256::digest(json!([sources, rounds]).to_string().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn extra(platform: Platform, segments: &[Segment], fingerprint: &str) -> Value {
    let segments: Vec<Value> = segments
        .iter()
        .map(|s| {
            json!({
                "matchId": s.match_id,
                "startRound": s.start_round,
                "endRound": s.end_round,
                "renumber": s.renumber,
            })
        })
        .collect();
    json!({ "merge": {
        "platform": platform.id(),
        "fingerprint": fingerprint,
        "segments": segments,
    }})
}

/// Stores the merged match, under the ID of an identical previous merge if one
/// exists, and returns the stored body.
pub async fn save(
    db: &PgPool,
    region: &str,
    platform: Platform,
    segments: &[Segment],
    merged: Merged,
) -> Result<String, sqlx::Error> {
    let fingerprint = fingerprint(segments, &merged.rounds);
    let extra = extra(platform, segments, &fingerprint).to_string();
    let mut body = merged.body;
    let mut retried = false;

    loop {
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT match_id FROM val_matches
             WHERE region = $1 AND extra->'merge'->>'platform' = $2
               AND extra->'merge'->>'fingerprint' = $3",
        )
        .bind(region)
        .bind(platform.id())
        .bind(&fingerprint)
        .fetch_optional(db)
        .await?;
        let reused = existing.is_some();
        let id = existing.unwrap_or_else(|| request::merged_id(platform, segments));

        body["matchInfo"]["matchId"] = json!(id);
        let text = body.to_string();
        let stored = sqlx::query(
            "INSERT INTO val_matches (region, match_id, body, fetched_at, extra)
             VALUES ($1, $2, $3, now(), $4::jsonb)
             ON CONFLICT (region, match_id) DO UPDATE
             SET body = EXCLUDED.body, fetched_at = EXCLUDED.fetched_at, extra = EXCLUDED.extra",
        )
        .bind(region)
        .bind(&id)
        .bind(&text)
        .bind(&extra)
        .execute(db)
        .await;

        match stored {
            Ok(_) => {
                tracing::info!(region, id, reused, "merged match stored");
                return Ok(text);
            }
            // A concurrent identical merge was inserted first: reuse its ID.
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() && !retried => {
                retried = true;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(match_id: &str, end_round: Option<i64>) -> Segment {
        Segment {
            match_id: match_id.to_string(),
            start_round: 0,
            end_round,
            renumber: false,
        }
    }

    fn round(match_id: &str, source_num: i64, round_num: i64) -> SourceRound {
        SourceRound {
            match_id: match_id.to_string(),
            source_num,
            round_num,
        }
    }

    #[test]
    fn fingerprint_ignores_how_the_same_rounds_were_requested() {
        let rounds = [round("a", 0, 0), round("b", 1, 1)];
        let open = [segment("a", None), segment("b", None)];
        let explicit = [segment("b", Some(1)), segment("a", Some(0))];
        assert_eq!(fingerprint(&open, &rounds), fingerprint(&explicit, &rounds));
    }

    #[test]
    fn fingerprint_changes_with_rounds_or_sources() {
        let rounds = [round("a", 0, 0), round("b", 1, 1)];
        let segments = [segment("a", None), segment("b", None)];
        let reference = fingerprint(&segments, &rounds);

        // Same final numbering, different source round.
        let shifted = [round("a", 0, 0), round("b", 2, 1)];
        assert_ne!(reference, fingerprint(&segments, &shifted));
        let sources = [segment("a", None), segment("c", None)];
        assert_ne!(reference, fingerprint(&sources, &rounds));
    }
}
