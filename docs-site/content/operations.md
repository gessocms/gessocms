+++
title = "Operations"
description = "Upgrades, health checks, backups, performance, and troubleshooting."
+++

Back up before every upgrade. Prefer a tagged GitHub release (or the matching GHCR image) over an arbitrary `main` commit.

## Upgrades and migrations

sqlx runs the files in `crates/gesso-db/migrations/` on process start (`CREATE IF NOT EXISTS` / `ALTER` as each file specifies). Stop the process, replace the binary (or rebuild the image), start it again. Do not skip versions if you maintain a fork that deletes migration files.

Before it changes an existing database, Gesso copies it to `backups/pre-upgrade-<date>-schema<N>.db` and keeps the last three copies. If the copy cannot be written, the upgrade does not start.

To go back to the older version, install it and restore that copy:

```sh
gesso restore --data-dir ./data ./data/backups/pre-upgrade-20260301-091500-schema25.db
```

A copy like this replaces only the database. An older Gesso refuses to open a database that a newer one has upgraded, and says which copy to restore.

The public site in `public/` is built from the database. At startup, before it accepts visitors, Gesso rebuilds that folder when it is missing, incomplete, or built by another version. The log says why.

Rebuild the editor before the Rust binary if you compile from source: the server embeds `editor/dist` at compile time.

```sh
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso-server
```

Docker: `docker compose -f deploy/docker-compose.yml build && docker compose -f deploy/docker-compose.yml up -d` with the same `/data` volume.

`gesso publish` is not a migration. After content changes, export again and deploy the folder.

## Health checks

`GET /healthz` returns `ok` with status 200. It is unauthenticated, not rate-limited, and includes no version or paths. Keep it that way.

`GET /metrics` is Prometheus text exposition (`gesso_up`, `gesso_build_info`, `gesso_process_start_time_seconds`, `gesso_users`, `gesso_sessions`). It is **not** public. Access is a matching `GESSO_METRICS_TOKEN` (`Authorization: Bearer` or `X-Gesso-Metrics-Token`), a loopback TCP peer with no `X-Forwarded-For`, `Forwarded`, or `X-Real-IP` header, or an owner session. Editors receive 403. Distinct from `POST /metrics/{site}` (Web Vitals ingest). Reverse proxies on the same host make internet clients look like loopback, so those headers disable the loopback shortcut.

The image HEALTHCHECK runs `gesso --healthcheck`, which GETs `http://127.0.0.1:<port>/healthz` over loopback (distroless has no curl). Exit 0 only if the status is 200 and the body is `ok`.

Orchestrators can probe the published port the same way. Do not put secrets in the probe path.

The process shuts down on SIGINT or SIGTERM and drains in-flight connections for about 10 seconds. A background worker publishes due scheduled pages for as long as the server runs; overdue pages publish after restart.

## Backups

Everything durable is under the data directory (`./data` or `/data`):

| Path | Contents |
| --- | --- |
| `gesso.db` | SQLite (WAL mode, `synchronous=NORMAL`). |
| `media/` | Content-addressed originals and variants. |
| `uploads/` | In-flight spool files. Usually empty at rest. |
| `backups/` | Archives created from **Settings → Backups**, and database copies from before upgrades. |
| `public/` | The built public site. Not in backups: Gesso builds it again from the database. |
| `pre-restore-<date>/` | What a restore replaced. Delete it once you are happy with the result. |
| `gesso.lock` | Held while Gesso runs. |

On Linux and macOS, Gesso gives the data directory mode `0700` and the database files `0600`. Two servers cannot use one data directory: the second one stops and says so.

`gesso backup` (and **Settings → Backups → Create & Download Backup**) uses SQLite `VACUUM INTO`, so a live WAL database can be snapshotted without stopping the server. The archive is a `.tar.gz` of `gesso.db`, `media/`, and a SHA-256 manifest.

```sh
gesso backup --out gesso-snapshot.tar.gz
gesso restore --data-dir ./data ./gesso-snapshot.tar.gz
```

Stop Gesso before `gesso restore`; it refuses while a server is using the data directory. What it does:

1. Unpacks the archive next to your data and checks everything: checksums, paths, symlinks, and that the database opens. Nothing of yours has changed yet.
2. Shows what the backup contains and asks. Pass `--yes` in scripts.
3. Moves the current database and `media/` to `pre-restore-<date>/` and puts the backup in their place. It does not touch `backups/` or any other file.

If the computer loses power in the middle, the next start finishes the job. If a step fails, the finished steps are undone. The public site is rebuilt at the next start.

Restore also reads backups made with an older version; the database is upgraded at the next start. The editor can verify an archive without restoring it.

With Docker, stop the container and run the same image once with the same volume:

```sh
docker compose stop gesso
docker compose run --rm gesso restore --yes /data/backups/<file>
docker compose start gesso
```

The database is not a substitute for the media folder. Rows without files are broken images.

AI provider keys, deploy tokens and two-step sign-in secrets are ciphertext in SQLite, sealed with `GESSO_SECRET`. Restoring a database onto a process with a different secret makes them unreadable. Users re-enter keys in the AI tab. People with two-step sign-in can still use their recovery codes, or a [reset](@/auth.md#lost-access) that also turns it off. Keep a copy of the secret, apart from the backups.

## Logs

Logs go to stderr. They have colours only in a terminal, and `NO_COLOR` turns those off. For a log collector, `--log-format json` (`GESSO_LOG_FORMAT=json`) writes one JSON object per line. Commands such as `gesso backup` print their result on stdout.

If Gesso cannot start, it prints one line that begins with `gesso:` and exits with status 1.

## Performance

| Lever | Default | Effect |
| --- | --- | --- |
| `--rate-limit-burst` / `--rate-limit-refill` | 120 / 30 | Editor and asset buckets per IP. `/healthz`, `GET /metrics`, and the public API skip this limiter. |
| `--public-rate-limit-*` | 60 / 10 | REST + GraphQL. |
| `--public-concurrency` | 2 | Public DB slots. Editor keeps the rest of the pool (max 5 connections). |
| `--media-max-uploads` | 4 | Concurrent uploads. |
| `--media-memory-mib` | 512 | Decode budget. A 24 MP image reserves on the order of 366 MiB. |
| Public `Cache-Control` | `public, max-age=60` | REST and successful GraphQL GET. `ETag` / `If-None-Match` → 304. |
| SQLite | WAL, 5 connections | Fine for a single editor team. Postgres is <span class="planned">planned</span>. |

Put a cache in front of `/api/v1` and `/media` if you expose them. The public site from `gesso publish` should be files on a CDN; that path does not use these knobs.

Rate-limit `POST /metrics/{site}` and `POST /forms/{id}` at the proxy. They are public.

## Troubleshooting

| Symptom | Likely cause |
| --- | --- |
| `another Gesso … is already using …` | A server already runs on this data directory. Stop it, or give this one its own `--data-dir`. |
| `this data was last used by a newer Gesso` | The database was upgraded. Install the newer version again, or restore the `pre-upgrade` copy named in the message. |
| Public site is not rebuilt, or `--public-dir` is refused | The folder must be writable and either empty or made by Gesso. Gesso does not write into a folder with other files. |
| 421 on `/editor/` | The host name is not the one in `--origin`. Set `GESSO_ORIGIN` to the address in your browser. |
| Nobody can sign in as owner | `gesso reset-owner` on the server. See [Lost access](@/auth.md#lost-access). |
| Two-step codes are refused | The clock of the phone or of the server is wrong. Codes from the previous and the next 30 seconds are accepted. |
| Passkey ceremony fails | Origin is `127.0.0.1` or does not match `--origin` / `--rp-id`. Use `localhost` locally. Password sign-in does not need this. |
| Signed in, then immediately signed out | Cookie is `__Host-` and `Secure`. Serve HTTPS, or localhost. |
| 403 `csrf token missing or invalid` | Writes need `x-csrf-token` equal to the `gesso_csrf` cookie (64 hex chars) and `Origin` matching `Host`. |
| 403 `cross-site request blocked` | `Origin` does not match `Host`. |
| 401 on `/api/editor` | No valid session cookie, or it expired (7 days). |
| 403 `not allowed` | Viewer called a write route. |
| 429 with `Retry-After` | Token bucket empty, or login lockout. `/healthz` should still work. |
| AI tab cannot save a key | Missing `--secret` (16+ characters). |
| AI prompt 422 about pending proposals | Keep or undo existing AI proposals on that page. |
| Publish slug refused | Reserved names (`index`, `media`, `con`, …) or invalid slug. |
| Scheduled page did not go live | Process was stopped (it publishes on restart if still due); draft changed (schedule becomes `stale`); submitter lost publish permission. |
| Static export missing pages | Only **published** snapshots are written. Publish in the editor first. |
| Public API 404 | No site matches `GESSO_PUBLIC_SITE` / `Host`, or several sites exist and none match. |
| GraphQL `__schema` empty errors | Introspection is off unless `--graphql-introspection`. |
| Image 422 | Over `--media-max-bytes`, `--media-max-pixels`, or the memory budget. |
| Forms collect nothing on the CDN | Hosted forms POST to the Gesso process, not the static folder. |

Logs use `tracing`. Set `RUST_LOG=gesso_server=debug` or `--log-level debug`. Secrets are redacted from `Debug`.

More failure modes: [Security](@/security.md), [Deploy](@/deploy.md).
