-- Osthelia — RiotRelay: League tables (PostgreSQL), applied at every startup.
--
-- Copyright (c) 2026 Osthelia — RiotRelay
-- License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
-- Repository: https://github.com/Osthelia/RiotRelay

-- Instances starting together apply the schemas one at a time. The script runs
-- as one transaction, which releases the lock when it ends.
SELECT pg_advisory_xact_lock(hashtext('riot_relay.schema'));

-- Match-V5 matches.
CREATE TABLE IF NOT EXISTS lol_matches (
    region     VARCHAR(16)  NOT NULL,
    match_id   VARCHAR(64)  NOT NULL,
    body       TEXT         NOT NULL,
    fetched_at TIMESTAMPTZ  NOT NULL,
    PRIMARY KEY (region, match_id)
);

-- Match-V5 timelines, kept separate from the matches.
CREATE TABLE IF NOT EXISTS lol_timelines (
    region     VARCHAR(16)  NOT NULL,
    match_id   VARCHAR(64)  NOT NULL,
    body       TEXT         NOT NULL,
    fetched_at TIMESTAMPTZ  NOT NULL,
    PRIMARY KEY (region, match_id)
);

-- Riot ID to account lookups, valid for three days (checked at read time).
-- Keyed by lowercased name and tag: Riot IDs are case-insensitive and the
-- account service is global, so there is no region column.
CREATE TABLE IF NOT EXISTS lol_accounts (
    game_name  VARCHAR(64)  NOT NULL,
    tag_line   VARCHAR(16)  NOT NULL,
    body       TEXT         NOT NULL,
    fetched_at TIMESTAMPTZ  NOT NULL,
    PRIMARY KEY (game_name, tag_line)
);
