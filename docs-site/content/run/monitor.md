+++
title = "Watch over the server"
description = "What a monitor can ask, where the logs are, and what a small server needs."
weight = 59
[extra]
group = "The server"
+++

1. **Let your monitor ask `/healthz` every minute**
   It answers `ok`.

```sh
curl -fsS http://localhost:4848/healthz
```

2. **Ask for details with a key**
   Start Gesso with `GESSO_METRICS_TOKEN`. Then this says whether the disk is full, a backup is late, or mail is stuck:

```sh
curl -fsS -H "Authorization: Bearer $GESSO_METRICS_TOKEN" \
  http://localhost:4848/healthz/details
```

3. **Send the problems to yourself**
   `problems` is an empty list when all is well.

## If it went wrong

- **401 or 403.** The key is missing or another one.
- **`problems` names something.** [What the answer says](#what-the-answer-says).

## What the answer says

```json
{
  "ok": false,
  "problems": ["backup"],
  "version": "0.1.0",
  "startedAt": 1782900000000,
  "database": { "ok": true, "bytes": 4194304 },
  "disk": { "ok": true, "freeBytes": 21474836480, "totalBytes": 42949672960 },
  "storage": { "ok": true, "usedBytes": 73400320, "limitBytes": 1073741824 },
  "publish": { "ok": true, "lastAt": 1782900100000, "error": null },
  "deploy": [{ "kind": "workers", "ok": true, "lastAt": 1782900110000, "error": null }],
  "backup": { "ok": false, "lastAt": 1782700000000, "maxAgeHours": 24 },
  "mail": { "ok": true, "waiting": 0, "failed": 0, "oldestWaitingAt": null },
  "switch": { "readOnly": true, "offline": false, "message": "We are moving to a new server.", "byHost": true }
}
```

`switch` is there only while the site is [closed](@/run/close.md#what-the-switches-do), which is no problem by itself. `byHost` says that it was closed with `gesso switch`, and not only by an owner.

`update` is there only while Gesso [looks for new versions](@/run/update.md#hear-of-a-new-version): `{ "ok", "newer", "security", "readAt" }`. `newer` is the newest version, or `null` when you have it. A newer version is a problem only when it, or one between, fixes a security problem.

The status is 200 while Gesso can read its database, also when `ok` is false: look at `problems`. A part has a problem when less than 256 MB or twice the size of the database is free on the disk, when 95 % of the [storage limit](#limits) is used, when the last publish or deploy failed, when a change has been in no backup for longer than `GESSO_BACKUP_MAX_AGE_HOURS`, or the last backup is dated in the future, or when a mail could not be sent in the last 24 hours or has waited for six hours. The same numbers are gauges in `/metrics`, with `gesso_ok{part="backup"}` and so on. Free space is not known on Windows.

`GET /healthz` returns `ok` with status 200. It is unauthenticated, not rate-limited, and includes no version or paths. Keep it that way.

`GET /metrics` is Prometheus text exposition (`gesso_up`, `gesso_build_info`, `gesso_process_start_time_seconds`, `gesso_users`, `gesso_sessions`). It is **not** public. Access is a matching `GESSO_METRICS_TOKEN` (`Authorization: Bearer` or `X-Gesso-Metrics-Token`), a loopback TCP peer with no `X-Forwarded-For`, `Forwarded`, or `X-Real-IP` header that asks for `localhost`, a loopback address or the host of `GESSO_ORIGIN`, or the session of somebody who may change the settings. Editors receive 403. Distinct from `POST /metrics/{site}` (Web Vitals ingest). Reverse proxies on the same host make internet clients look like loopback, so those headers disable the loopback shortcut.

The image HEALTHCHECK runs `gesso --healthcheck`, which GETs `http://127.0.0.1:<port>/healthz` over loopback (distroless has no curl). Exit 0 only if the status is 200 and the body is `ok`.

Orchestrators can probe the published port the same way. Do not put secrets in the probe path.

The process shuts down on SIGINT or SIGTERM and drains in-flight connections for about 10 seconds. A background worker publishes due scheduled pages for as long as the server runs; overdue pages publish after restart.

## Logs

Logs go to stderr. They have colors only in a terminal, and `NO_COLOR` turns those off. For a log collector, `--log-format json` (`GESSO_LOG_FORMAT=json`) writes one JSON object per line. Commands such as `gesso backup` print their result on stdout.

If Gesso cannot start, it prints one line that begins with `gesso:` and exits with status 1.

Logs use `tracing`. Set `RUST_LOG=gesso_server=debug` or `--log-level debug`. Secrets are redacted from `Debug`.

## Limits

`GESSO_STORAGE_LIMIT_MIB` limits the pictures and files of the media library together, with their smaller versions. The database, backups and the published site do not count. An upload that would go over it is refused with a message that says so, an import leaves files out and lists them, and the media library shows how much is used. Uploads that run at the same time count together. A lower limit deletes nothing. What an upload had written when the server was stopped hard is removed by itself after the next start.

## Performance

Every limit per IP counts in four shares of the same size, so [other websites cannot use up what your people need](@/run/security.md#other-websites).

| Lever | Default | Effect |
| --- | --- | --- |
| `--rate-limit-burst` / `--rate-limit-refill` | 120 / 30 | Editor, sign-in and the API of the editor, per IP. `/healthz`, `GET /metrics`, the public API, the published site and the files of the editor skip this limiter. |
| `--site-rate-limit-burst` / `--site-rate-limit-refill` | 4000 / 1000 | Published pages, media and hosted forms, per IP. Over it, visitors get a short HTML page with `Retry-After`. |
| Compression | at publish | Brotli and gzip copies of HTML, CSS, SVG, XML, JSON and scripts, chosen by `Accept-Encoding`. |
| `--public-rate-limit-*` | 60 / 10 | REST + GraphQL. |
| `--public-cache-mib` | 64 | Answers of REST and GraphQL that are still right. Each one is worked out once and given again until something changes that visitors can see, whoever changes it, so nobody gets an older one. Drafts that are saved and page views that are counted do not matter. The limit counts what the system gives out for an answer, so a little less than that is text. It is only taken for what visitors ask: with 20,000 posts asked for in turn, Gesso held 53 MB in all, and 30 MB with a limit of 8. The memory is freed when nobody asks for 5 minutes. 0 works out every answer anew. |
| `--public-concurrency` | half of the processor cores, 2 to 4 | Answers of REST and GraphQL that are worked out at the same time. Each of them can keep one core busy, and one costs a little more while others are worked out beside it. Many addresses that ask for one filter after another take all but one of these: up to three cores with four, and one core with 2. More than 16 count as 16, so the editor always keeps three connections to the database. A free place goes to the address that has the fewest, and one place is kept for questions that an index answers, so a slow filter of one visitor does not hold up the others. |
| `TOKIO_WORKER_THREADS` | 2, or 1 on one core | Threads that take requests and send answers. The database, publishing and pictures have threads of their own. On an Apple M5 with Linux in a virtual machine, two sent the page of a post about 48,000 times a second and four about 73,000 times, on four cores with 32 connections, on December 30, 2026 ([source](https://github.com/gessocms/gessocms/pull/106)). With many visitors on more than two cores, more threads send more pages. Each page takes a little more processor time then. A variable of the environment, not an option. |
| `--media-max-uploads` | 4 | Concurrent uploads. |
| `--media-memory-mib` | 512, or half of the memory when that is less | Decode budget. An image reserves 14 bytes for each pixel and 6 for each byte of its file: a 12 MP JPEG of 4 MB takes 184 MiB, a 24 MP one of 10 MB 378 MiB, and a 4 MP cut-out saved as a PNG of 11 MB 118 MiB. |
| Public `Cache-Control` | `public, max-age=60` | REST and successful GraphQL GET. `ETag` / `If-None-Match` → 304. |
| SQLite | WAL, `--public-concurrency` and 3 more connections | Fine for a single editor team. No other database is supported. |

### Many visitors without a proxy

Gesso holds 1,024 connections at once. A browser keeps its connections open after a page, in case the visitor goes on, so most of them have nothing to do.

- **While there is room**, a connection without a request stays for 10 seconds.
- **When fewer than 64 places are free**, each new visitor takes the place of the connection that was idle longest. It had at least one second. An answer that is still on its way is never cut off, and a visitor who goes on reading connects again without noticing. The log says so once a minute at most: `places for connections are taken`.
- **When everybody is busy**, new visitors wait until a place is free. Slow downloads of large files and open editors count as busy.

Before idle ones made room, this limit was reached at about 100 new visitors a second, although the processor had little to do. How many it is now has not been measured. A page with several pictures takes more than one connection from each browser. If you expect more than some hundred people in the same second, put [a web server in front](@/run/proxy.md): it holds the connections of the visitors, and shares a few with Gesso. Finished files at [a host](@/run/hosts.md) need none of the places.

### Small servers

One core and 512 MB of memory are enough for a site with thousands of posts, and need no settings:

- Nothing runs while nothing is due. A worker sleeps until the next schedule, mail or webhook, and looks once a minute in case the clock was set or a script wrote to the database. Form responses past their retention period are deleted once an hour, and suggestions that nobody decided about in 30 days are cleared away with them.
- Open screens hear what others do on one connection for each tab. At most 100 of them are open at once and 4 for each person. Further tabs ask now and then instead. A tab that nobody looks at has none, and without any the server does nothing for them. A reverse proxy has to pass `/api/editor/stream` on without collecting it first. Gesso asks nginx for that with `X-Accel-Buffering`.
- Publishing uses at most three threads and pictures at most four, and never more than there are cores.
- Pictures are decoded one after the other when the memory for them is short, and one that needs more than the budget is decoded alone. The largest, 24 megapixels in a file of 25 MB, reserves 471 MiB. A JPEG with more pixels, such as a photo of 48 megapixels from a phone, is read in a smaller size and reserves no more than that. To keep more memory for other programs, lower `--media-max-pixels` and `--media-max-bytes`: with 12000000 and 10485760 no picture reserves more than 221 MiB.
- If you set `--media-memory-mib` yourself, a picture that does not fit in it is refused. Gesso logs a warning at start when the two limits above allow such pictures.
- `--media-max-uploads 1` takes one upload at a time.

Put a cache in front of `/api/v1` and `/media` if you expose them. The public site from `gesso publish` should be files on a CDN; that path does not use these knobs.

Rate-limit `POST /metrics/{site}` and `POST /forms/{id}` at the proxy. They are public.
