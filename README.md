
# 💻 GC Stats Riot Relay

A simple micro-service used to cache Riot Match API responses (Valorant and League)
Because Riot is keeping matchs for only 3 months (Except for the esports clients), we're storing the matches in our databases, to be able to fetch the entire match again later 

> [!CAUTION]
> This project isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.


---

|                                                                        Build Status                                                                         |                       Latest Version                                                    |
|:-----------------------------------------------------------------------------------------------------------------------------------------------------------:|:---------------------------------------------------------------------------------------:|
| [![CI/CD Pipeline](https://github.com/Osthelia/RiotRelay/actions/workflows/main.yml/badge.svg)](https://github.com/Osthelia/RiotRelay/actions/workflows/main.yml) |![GitHub release (latest by date)](https://img.shields.io/github/v/release/Osthelia/RiotRelay) 

---

## 📋 Presentation
This repository contains the Rust relay caching Valorant and League matches from the Riot API.

Each game lives in its own module under `src/games`, with its routes and its SQL file in `sql`.

## 🤝 License
License: This project is licensed under the Osthelia Free License v2.0 - see the [LICENSE](https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md) file for details.

## 🛠 Tech Stack

- **Webserver:** Axum
- **Database:** PostgreSQL 15+ (With SQLx)

## 🔌 API

All endpoints (except the health ones) require an `Authorization` header holding the auth key of the calling platform, bare or as `Bearer <key>`. Every response carries an `X-Cache` header.

### Valorant

| Endpoint | Description |
|---|---|
| `GET /val/match/{region}/{id}` | Returns the match from cache (`X-Cache: HIT` + `X-Cache-Fetched-At`), or fetches it from Riot and caches it (`X-Cache: MISS`) |
| `POST /val/match/{region}/{id}/renew` | Fetches the match from Riot again and replaces the cached copy (`X-Cache: RENEWED`). If Riot fails, the old copy is kept (`X-Cache: RENEW-FAILED` + `X-Cache-Preserved: true`) |
| `POST /val/match/{region}/merge` | Builds one match out of the rounds of several remade matches (see below) |
| `GET /val/matches/{region}/by-puuid/{puuid}` | Matchlist of a player, as Riot sends it, never cached (`X-Cache: BYPASS`) |
| `GET /val/account/{region}/by-riot-id/{game_name}/{tag_line}` | Riot account from a Riot ID, never cached. `region` is one of `americas`, `asia`, `europe`, `esports` |

The same routes also answer without the `/val` prefix.

`region` must be one of: `ap`, `br`, `esports`, `eu`, `kr`, `latam`, `na`.

### League

| Endpoint | Description |
|---|---|
| `GET /lol/match/{region}/{id}` | League match (Match-V5), cached like a Valorant match |
| `POST /lol/match/{region}/{id}/renew` | Fetches the match again (`RENEWED`, or `RENEW-FAILED` + `X-Cache-Preserved`) |
| `GET /lol/match/{region}/{id}/timeline` | Match timeline, cached like the match |
| `POST /lol/match/{region}/{id}/timeline/renew` | Fetches the timeline again |
| `GET /lol/matches/{region}/by-puuid/{puuid}` | Match IDs of a player, never cached (`X-Cache: BYPASS`). Optional query: `type` (`ranked`, `normal`, `tourney`, `tutorial`), `startTime` / `endTime` (epoch seconds, `endTime` after `startTime`), `start` (0 or more), `count` (1 to 100, default 20). Other parameters are dropped |
| `GET /lol/account/{region}/by-riot-id/{game_name}/{tag_line}` | Riot account from a Riot ID, cached for three days. Case insensitive, and the region does not matter for the cache. `game_name`: 3 to 16 characters without `#`, `/` or control characters, `tag_line`: 3 to 5 letters or digits |

`region` must be one of: `americas`, `asia`, `europe`, `sea`. The account route sends `sea` to the `asia` host, as account-v1 has no `sea` host.

A League route without a League API key answers `503` with `league_not_configured` (`valorant_not_configured` on the Valorant side). Cached data is still served.

### Merging matches

```json
{
  "segments": [
    { "matchId": "...", "startRound": 0, "endRound": 3 },
    { "matchId": "...", "startRound": 0, "renumber": true }
  ]
}
```

- 2 to 5 segments. `endRound` defaults to the last round, `renumber` appends the segment after the previous rounds.
- The merged match ID starts with the prefix of the calling platform: `GCS-` (GC Stats) or `PLA-` (Playora).
- The parameters are saved in the `extra` column. Merging the same rounds of the same matches again, in the same region and for the same platform, updates the existing merged match and keeps its ID, even if the request is written differently.
- Matches merged by an earlier version have no saved parameters: only the exact same request updates them.

### Health

| Endpoint | Description |
|---|---|
| `GET /health` | `{"status", "version", "val", "lol"}`, where `val` / `lol` tell whether the game has an API key. `status` is `degraded` when one game database is down, and the answer is `503` when all are. A database is down when it does not answer within 2 seconds or its tables are not created yet |
| `GET /health/{game}` | Health of one game (`val` or `lol`): `{"status", "game", "version", "apiKey"}`, `503` when its database is down |

## ⚙️ Configuration

| Variable | Description |
|---|---|
| `GCS_AUTH_KEY` | Auth key of GC Stats. `AUTH_KEY` is still read when it is unset |
| `PLAYORA_AUTH_KEY` | Auth key of Playora |
| `DATABASE_URL` | Database used by every game |
| `VAL_DATABASE_URL`, `LOL_DATABASE_URL` | Optional database of one game, instead of `DATABASE_URL` |
| `RIOT_API_KEY` | Riot API key used by every game |
| `VAL_RIOT_API_KEY`, `LOL_RIOT_API_KEY` | Optional Riot API key of one game, instead of `RIOT_API_KEY` |
| `BIND_ADDR` | Optional, default `0.0.0.0:3000` |
| `RUST_LOG` | Optional log filter, default `info,sqlx=warn` |
| `LOG_FORMAT` | `json` for structured logs, text otherwise |
| `SENTRY_DSN` | Optional, enables Sentry |
| `SENTRY_ENVIRONMENT` | Optional Sentry environment, default `production` for release builds |
| `SENTRY_TRACES_SAMPLE_RATE` | Optional share of requests whose performance is traced, from `0` to `1`, default `1` |

At least one auth key and one Riot API key are required, and platforms cannot share an auth key.

If `RIOT_API_KEY` only has access to one game, set the key of that game (for example `VAL_RIOT_API_KEY`) instead, so the other game is reported as not configured.

### Databases

Tables are created at startup, prefixed by their game (`val_matches`, `lol_matches`, `lol_timelines`, `lol_accounts`). The relay still starts when a database is unavailable: it waits 5 seconds at most, then serves while retrying in the background.

An existing `matches` table is renamed to `val_matches`, keeping its rows. A `matches` view stays in place so that the previous version keeps working during an update or a rollback.

Data is never moved between databases. To give a game its own database when it already has data, copy its tables there first.

## 📈 Logging and Sentry

Logs go to the standard output. Every request writes one `request handled` line, except successful health checks:

| Field | Description |
|---|---|
| `request_id` | The caller's `X-Request-Id` (letters, digits and dashes, 64 characters at most), or a new one. Returned in the `X-Request-Id` header |
| `platform` | Calling service (`gcs` or `playora`), absent when not authenticated |
| `method`, `path`, `route` | Request line and matched route |
| `params`, `query`, `body` | Arguments. Bodies are only logged for authenticated requests, cut after 4096 characters |
| `peer`, `user_agent` | Caller address and user agent |
| `status`, `error` | Response status, with the response body when it is an error |
| `cache`, `preserved` | `X-Cache` and `X-Cache-Preserved` of the response (`HIT`, `MISS`, `RENEWED`...) |
| `duration_ms` | Handling time |

The level follows the status: `INFO`, `WARN` from 400, `ERROR` from 500. Calls to Riot (URL, status, duration), cache writes, merges and database failures are logged too, with the fields of the request that caused them. Auth keys and Riot API keys are never logged.

Failed health checks are logged like any request. `RUST_LOG=info,sqlx=warn,access=debug` also shows the successful ones.

With `SENTRY_DSN` set, Sentry also receives:

- **Logs**: every `INFO`, `WARN` and `ERROR` line with the fields above, including one line for every request, except successful health checks. `RUST_LOG` does not filter them.
- **Performance**: one transaction per request, except health checks. `SENTRY_TRACES_SAMPLE_RATE` lowers the share.
- **Errors and panics**: tagged with `platform` and `request_id`, with the previous logs of the request as breadcrumbs.

This data includes Riot IDs, PUUIDs, request bodies and caller addresses.

## ⚠️ Usage

This service is used in an internal environment only. Publicly exposing it might go against Riot's Developer Policies.

From our research, it's not explicitly forbidden, but it falls in a gray zone (the closest applicable rule being "one product per key" in Riot's General Policies: https://developer.riotgames.com/policies/general). For that reason, this service stays private and internal to Osthelia platforms.

## ⚙️ Installation

### Option 1: Docker - Recommended
The easiest way to get started without installing Rust or PostgreSQL locally.

1. **Clone the repo:**
   ```bash
   git clone https://github.com/Osthelia/RiotRelay.git
   cd RiotRelay
   ```
2. **Copy .env**
   ```bash
   cp .env.example .env
   ```
   Edit the files, and set your own variables

3. **Build and launch it via Docker**
   ```bash
   docker build -t riotrelay .
   docker run -d --env-file .env -p 3000:3000 riotrelay
   ```

### Option 2: Manual Installation (From Source)
1. **Requirements:** Rust, Cargo & PostgreSQL
2. **Commands:**
   ```bash
   cargo run
   ```

---
## 🤝 Contributing
Interested in helping? Please refer to our [CONTRIBUTING.md](https://github.com/Osthelia/RiotRelay/blob/main/CONTRIBUTING.md) for guidelines on how to submit pull requests.
