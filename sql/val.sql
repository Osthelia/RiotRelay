-- Osthelia — RiotRelay: Valorant tables (PostgreSQL), applied at every startup.
--
-- Copyright (c) 2026 Osthelia — RiotRelay
-- License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
-- Repository: https://github.com/Osthelia/RiotRelay

-- Instances starting together apply the schemas one at a time. The script runs
-- as one transaction, which releases the lock when it ends.
SELECT pg_advisory_xact_lock(hashtext('riot_relay.schema'));

-- Renames the unprefixed table, keeping its rows. The view lets a previous
-- version keep working during a rolling update or a rollback.
DO $$
BEGIN
    IF to_regclass('val_matches') IS NULL AND to_regclass('matches') IS NOT NULL THEN
        ALTER TABLE matches RENAME TO val_matches;
        ALTER INDEX IF EXISTS matches_pkey RENAME TO val_matches_pkey;
        CREATE VIEW matches AS SELECT region, match_id, body, fetched_at FROM val_matches;
    END IF;
END $$;

CREATE TABLE IF NOT EXISTS val_matches (
    region     VARCHAR(16)  NOT NULL,
    match_id   VARCHAR(64)  NOT NULL,
    body       TEXT         NOT NULL,
    fetched_at TIMESTAMPTZ  NOT NULL,
    PRIMARY KEY (region, match_id)
);

-- Additional data about a match, such as merge parameters.
ALTER TABLE val_matches ADD COLUMN IF NOT EXISTS extra JSONB;

-- One stored match per distinct merge (rows without merge data are ignored).
CREATE UNIQUE INDEX IF NOT EXISTS val_matches_merge_unique ON val_matches (
    region,
    (extra->'merge'->>'platform'),
    (extra->'merge'->>'fingerprint')
);
