+++
title = "Operations"
description = "Upgrades, health checks, backups, performance, and troubleshooting."
+++

Back up before every upgrade. Prefer a tagged GitHub release (or the matching GHCR image) over an arbitrary `main` commit.

## Upgrades and migrations

Stop the process, replace the binary (or rebuild the image), start it again. On start, Gesso brings the database to the version it needs, with the files in `crates/gesso-db/migrations/`. Do not skip versions if you maintain a fork that deletes migration files.

Before it changes an existing database, Gesso copies it to `backups/pre-upgrade-<date>-schema<N>.db` and keeps the last three copies. If the copy cannot be written, the upgrade does not start. A copy made before secrets were encrypted holds them as plain text, see [Secrets at rest](@/security.md#secrets-at-rest).

To go back to the older version, install it and restore that copy:

```sh
gesso restore --data-dir ./data ./data/backups/pre-upgrade-20260301-091500-schema25.db
```

A copy like this replaces only the database. An older Gesso refuses to open a database that a newer one has upgraded, and says which copy to restore.

The public site in `public/` is built from the database. At startup, before it accepts visitors, Gesso brings that folder up to date when it is missing, incomplete, behind the database, or built by another version. The log says why. If that takes longer than 30 seconds, Gesso starts to answer and visitors get the previous build until the new one is ready.

### From the first public version

This is for sites made with the code of 21 December 2026 (commit `ed2ef9e`). The first start builds every published page again, and the HTML differs from before. Sites from later code keep their files byte for byte.

What a visitor can see:

- Text blocks with formatting have a line height of 1.65, underlined links, a bar beside quotes, a box around code, and headings of their own sizes. Look at pages that have long texts first.
- With the extension for a table of contents, the table stands inside the page after its first heading and can be folded. The reading time stands there too.
- A film or map keeps the size that you gave it.
- A picture beside other blocks in a row keeps its shape. If you gave it a width in percent, it now takes that share of the row, and if you set how it grows or shrinks, that counts now. Such a picture can be smaller or larger than before.
- The page for addresses that do not exist has a new look.

What only programs see:

- The content of a page is inside `<main id="site-content">`, styles have a fixed order, and long words break instead of making a phone scroll sideways.
- A picture can also be offered as WebP in its full size, and pages have packed copies (`.br`, `.gz`) next to them.
- As long as a site has only the placeholder as its address, it has no canonical links and no sitemap. Set the address under **Settings → Site**.
- Feeds and structured data name the language, films of YouTube and Vimeo are told the address of your site, which their players ask for, and a `_headers` file is written. The word counts in `analytics.json` can differ slightly.

Before the upgrade, keep a copy of `public/`. Afterwards, compare your most important pages with it.

Rebuild the editor before the Rust binary if you compile from source: the server embeds `editor/dist` at compile time.

```sh
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso
```

Docker: `docker compose -f deploy/docker-compose.yml build && docker compose -f deploy/docker-compose.yml up -d` with the same `/data` volume.

`gesso publish` is not a migration. After content changes, export again and deploy the folder.

## Health checks

`GET /healthz` returns `ok` with status 200. It is unauthenticated, not rate-limited, and includes no version or paths. Keep it that way.

`GET /metrics` is Prometheus text exposition (`gesso_up`, `gesso_build_info`, `gesso_process_start_time_seconds`, `gesso_users`, `gesso_sessions`). It is **not** public. Access is a matching `GESSO_METRICS_TOKEN` (`Authorization: Bearer` or `X-Gesso-Metrics-Token`), a loopback TCP peer with no `X-Forwarded-For`, `Forwarded`, or `X-Real-IP` header, or an owner session. Editors receive 403. Distinct from `POST /metrics/{site}` (Web Vitals ingest). Reverse proxies on the same host make internet clients look like loopback, so those headers disable the loopback shortcut.

`GET /healthz/details` asks for the same key as `/metrics` and answers with JSON for a monitor:

```json
{
  "ok": false,
  "problems": ["backup"],
  "version": "0.0.1",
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

`switch` is there only while the site is [closed](@/publish.md#close-the-site-for-a-while), which is no problem by itself. `byHost` says that it was closed with `gesso switch`, and not only by an owner.

The status is 200 while Gesso can read its database, also when `ok` is false: look at `problems`. A part has a problem when less than 256 MB or twice the size of the database is free on the disk, when 95 % of the [storage limit](#limits) is used, when the last publish or deploy failed, when the last backup is older than `GESSO_BACKUP_MAX_AGE_HOURS`, or when a mail could not be sent in the last 24 hours or has waited for six hours. The same numbers are gauges in `/metrics`, with `gesso_ok{part="backup"}` and so on. Free space is not known on Windows.

The image HEALTHCHECK runs `gesso --healthcheck`, which GETs `http://127.0.0.1:<port>/healthz` over loopback (distroless has no curl). Exit 0 only if the status is 200 and the body is `ok`.

Orchestrators can probe the published port the same way. Do not put secrets in the probe path.

The process shuts down on SIGINT or SIGTERM and drains in-flight connections for about 10 seconds. A background worker publishes due scheduled pages for as long as the server runs; overdue pages publish after restart.

## Backups

One site is one process and one data directory. Two sites are two processes with a data directory, a port and an address each; nothing is shared between them, so each can be moved, restored or deleted alone. Do not put a data directory on a network file system, and do not start a second process on it.

Everything durable is under the data directory (`./data` or `/data`):

| Path | Contents |
| --- | --- |
| `gesso.db` | SQLite (WAL mode, `synchronous=NORMAL`). |
| `secret.key` | The key that encrypts saved passwords and API keys, when `GESSO_SECRET` is not set. Mode `0600`. **Not in backups.** |
| `media/` | Content-addressed originals and variants. |
| `uploads/` | In-flight spool files. Usually empty at rest. |
| `imports/` | Uploaded exports until their import is done. **Not in backups.** |
| `backups/` | Archives created from **Settings → Backups**, and database copies from before upgrades. |
| `public/` | The published site. Not in backups: Gesso builds it again from the database. Beside it `.public.gesso-cache` and, on large sites, `.public.gesso-spare` (as large as the site without its hard-linked images). |
| `pre-restore-<date>/` | What a restore replaced. Delete it once you are happy with the result. |
| `gesso.lock` | Held while Gesso runs. |

On Linux and macOS, Gesso gives the data directory mode `0700` and the database files `0600`. If another program reads the published files directly, such as Nginx with its own user, point `--public-dir` at a folder outside the data directory. Two servers cannot use one data directory: the second one stops and says so.

`gesso backup` (and **Settings → Backups → Create and download**) uses SQLite `VACUUM INTO`, so a live WAL database can be snapshotted without stopping the server. The archive is a `.tar.gz` of `gesso.db`, `media/`, and a SHA-256 manifest.

```sh
gesso backup --out gesso-snapshot.tar.gz
gesso restore --data-dir ./data ./gesso-snapshot.tar.gz
```

Stop Gesso before `gesso restore`; it refuses while a server is using the data directory. What it does:

1. Unpacks the archive next to your data and checks everything: checksums, paths, symlinks, and that the database opens. Nothing of yours has changed yet.
2. Shows what the backup contains and asks. Pass `--yes` in scripts.
3. Moves the current database and `media/` to `pre-restore-<date>/` and puts the backup in their place. It does not touch `backups/` or any other file.

If the computer loses power in the middle, the next start finishes the job. If a step fails, the finished steps are undone. The public site is rebuilt at the next start.

People, roles, passwords and two-step sign-in go back to what they were when the backup was made. Someone you removed since then is a member again, and an old password works again, so check **Settings → People** after a restore. Every session, open invite, reset link, preview link and [connected AI app or key](@/ai-apps.md) in the backup is [ended](@/auth.md#what-ends), and everyone signs in again. What an app had suggested still waits for a person.

Passkeys, webhooks, publishing targets and saved keys are back as well: look through **Settings** for those you removed since. What was scheduled between the backup and now does not go live by itself, because somebody may have called it off. Whoever scheduled it is told. Later dates stay, so check the **Calendar** too.

Mails that were waiting in the backup are dropped, because most of them went out long ago. Webhook deliveries that were waiting are listed as failed with the reason "a backup was restored". If a receiver never got one, send it again from the list.

Restore also reads backups made with an older version; the database is upgraded at the next start. The editor can verify an archive without restoring it.

With Docker, stop the container and run the same image once with the same volume:

```sh
docker compose stop gesso
docker compose run --rm gesso restore --yes /data/backups/<file>
docker compose start gesso
```

The database is not a substitute for the media folder. Rows without files are broken images.

Mail passwords, webhook secrets and addresses, deploy credentials, AI keys, the client secret of the identity provider and two-step sign-in secrets are encrypted in the database with `GESSO_SECRET`, or with `secret.key` when that is unset. A backup leaves the key out, because an archive with both is as good as plain text. Keep a copy of the key in a password manager or a secret store.

| Restoring | What to do |
| --- | --- |
| On the same data directory | Nothing. `gesso restore` keeps the `secret.key` that is there. |
| On a new machine | Start with the same `GESSO_SECRET`, or put your copy of `secret.key` in the data directory before the first start. |
| Without the key | Content, people and settings work. Enter the saved passwords and API keys again. People with two-step sign-in use a recovery code, or a [reset](@/auth.md#lost-access) that also turns it off. |

For a self-contained archive, for example one that goes straight into encrypted storage, run `gesso backup --include-key`. A backup made with **Create and download** never contains the key.

The editor keeps its newest 20 backups on the server. `GESSO_BACKUPS_KEEP` changes that number.

## Move to another server

A site moves whole, in either direction: from your computer to a server, from one server to the next, and back.

1. On the old server, open **Settings → Site** and turn on **Nobody can change anything**, so that nothing is lost on the way.
2. Open **Settings → Backups** and choose **Make a backup for another server**. It asks for your password or passkey, because the file has the key to the saved passwords in it. Keep it like a password, and delete it afterwards.
3. Start Gesso on the new server with an empty data directory. On its first screen, choose **Move a site here from another server** and pick the file. Gesso checks it and shows what is in it before anything happens.
4. Choose **Move it here**. Gesso puts the site in place and starts again, which takes a moment. Sign in with the password you had.
5. Under **Settings → Site**, correct the public address if it has changed.
6. On the old server, [delete everything](#delete-everything). That works while it is closed. Or leave it closed, which costs next to nothing. Do not open it again: what was planned there would go live there too, and it would send the site to the same hosts and webhooks as the new one.

| Comes along | Does not |
| --- | --- |
| Pages, drafts, versions, also the hourly ones, posts, templates, forms and their messages | Sessions: everybody signs in again |
| [Suggestions](@/ai-apps.md) that wait, and what was decided about others | A file that an app had not sent yet: discard that part, or connect the app again and ask for a new suggestion |
| Pictures and files | Passkeys, when the host name of the editor changes. A passkey belongs to one host name. People sign in with their password and add a new one. |
| People, roles, passwords, recovery keys, two-step sign-in | Open invitations, reset links, preview links, links for support, connected AI apps and keys |
| Saved passwords for mail, hosts and webhooks, everybody's own AI key and the one of the team, and what they used each month | `GESSO_SECRET` and every other variable or flag: set them on the new server |
| The audit log | Backups that are on the old server, and the read-only switch |
| The [locations](@/brand-network.md) of a head office, and its key | The connection of a location to its head office: connect again with a new invitation |
| Planned pages whose time is still to come | Mail and webhooks that were waiting, and plans whose time has passed |

- **Hosts and webhooks come along too.** The new server sends the site to the same places as the old one. Do not let both run with changes going live.
- **A backup without the key** works as well. The first screen then asks for the key: the content of `secret.key`, or the value of `GESSO_SECRET`, of the old server. Without it, you enter saved passwords again, and nobody can use the codes of their app any more. Then choose an owner on that screen: that person comes in without a code and chooses a new password, and gives the others a [reset link](@/auth.md#lost-access) that also turns off two-step sign-in.
- **When no owner has a password**, only passkeys, and the host name changes, choose an owner on the same screen. That person chooses a new password next. Whoever is at the first screen can already take over an empty server, so this gives nobody more than they had.
- **A large site** can be larger than what a proxy in front of Gesso lets through. Raise its limit for `/api/auth/move`, or copy the file to the server and use `gesso restore`, which needs no browser.
- The first screen asks for the setup token that a new server prints, as it does for a new site.

If something goes wrong while the site is put in place, or Gesso does not start with it, the server is as it was before and says so on the first screen. A key in the backup that is damaged or opens nothing is left out: the server keeps its own, and the first screen asks for the right one. The backup is not unpacked any further than the [storage limit](#limits) and the free space on the disk allow.

## Delete everything

**Settings → Backups → Delete everything** asks for the name of the site and your password or passkey. It deletes the database, pictures and files, the published site, the key, and every backup and copy in the data directory. Gesso then starts again as on the first day and shows a new setup token once. `gesso erase` does the same while Gesso is stopped, for when nobody can sign in. It also ends what was switched on with `gesso switch`; an owner who deletes everything in the editor does not.

Owners can delete everything also while the site is [closed](@/publish.md#close-the-site-for-a-while), whoever closed it: what is on the server is theirs. If you run servers for others and have to keep something, keep a copy of the data directory. After that, a server that you closed with `gesso switch` takes no new site until you open it.

What is somewhere else stays there: copies at hosts such as Cloudflare or a bucket, backups you downloaded, snapshots of the disk, and files outside the data directory. Delete those there. On an SSD or a copy-on-write disk, deleted files can stay readable to whoever has the disk itself; only an encrypted disk helps against that.

## Limits

`GESSO_STORAGE_LIMIT_MIB` limits the pictures and files of the media library together, with their smaller versions. The database, backups and the published site do not count. An upload that would go over it is refused with a message that says so, an import leaves files out and lists them, and the media library shows how much is used. Uploads that run at the same time count together. A lower limit deletes nothing. What an upload had written when the server was stopped hard is removed by itself after the next start.

## Logs

Logs go to stderr. They have colors only in a terminal, and `NO_COLOR` turns those off. For a log collector, `--log-format json` (`GESSO_LOG_FORMAT=json`) writes one JSON object per line. Commands such as `gesso backup` print their result on stdout.

If Gesso cannot start, it prints one line that begins with `gesso:` and exits with status 1.

## Performance

Every limit per IP counts in four shares of the same size, so [other websites cannot use up what your people need](@/security.md#other-websites).

| Lever | Default | Effect |
| --- | --- | --- |
| `--rate-limit-burst` / `--rate-limit-refill` | 120 / 30 | Editor, sign-in and the API of the editor, per IP. `/healthz`, `GET /metrics`, the public API, the published site and the files of the editor skip this limiter. |
| `--site-rate-limit-burst` / `--site-rate-limit-refill` | 4000 / 1000 | Published pages, media and hosted forms, per IP. Over it, visitors get a short HTML page with `Retry-After`. |
| Compression | at publish | Brotli and gzip copies of HTML, CSS, SVG, XML, JSON and scripts, chosen by `Accept-Encoding`. |
| `--public-rate-limit-*` | 60 / 10 | REST + GraphQL. |
| `--public-cache-mib` | 8 | Answers of REST and GraphQL that are still right. Each one is worked out once and given again until something is stored in the database, whoever stores it, so nobody gets an older one. The limit counts what the system gives out for an answer, so a little less than that is text. The memory is freed when nobody asks for 5 minutes. 0 works out every answer anew. |
| `--public-concurrency` | half of the processor cores, 2 to 4 | Answers of REST and GraphQL that are worked out at the same time. Each of them can keep one core busy, and one costs a little more while others are worked out beside it. Many addresses that ask for one filter after another take all but one of these: up to three cores with four, and one core with 2. More than 16 count as 16, so the editor always keeps three connections to the database. A free place goes to the address that has the fewest, and one place is kept for questions that an index answers, so a slow filter of one visitor does not hold up the others. |
| `TOKIO_WORKER_THREADS` | 2, or 1 on one core | Threads that take requests and send answers. The database, publishing and pictures have threads of their own. Two send tens of thousands of pages in a second. More take more processor time for each page, because they wait for each other. A variable of the environment, not an option. |
| `--media-max-uploads` | 4 | Concurrent uploads. |
| `--media-memory-mib` | 512, or half of the memory when that is less | Decode budget. An image reserves 14 bytes for each pixel and 6 for each byte of its file: a 12 MP JPEG of 4 MB takes 184 MiB, a 24 MP one of 10 MB 378 MiB, and a 4 MP cut-out saved as a PNG of 11 MB 118 MiB. |
| Public `Cache-Control` | `public, max-age=60` | REST and successful GraphQL GET. `ETag` / `If-None-Match` → 304. |
| SQLite | WAL, `--public-concurrency` and 3 more connections | Fine for a single editor team. No other database is supported. |

### Small servers

One core and 512 MB of memory are enough for a site with thousands of posts, and need no settings:

- Nothing runs while nothing is due. A worker sleeps until the next schedule, mail or webhook, and looks once a minute in case the clock was set or a script wrote to the database. Form responses past their retention period are deleted once an hour, and suggestions that nobody decided about in 30 days are cleared away with them.
- Open screens hear what others do on one connection for each tab. At most 100 of them are open at once and 4 for each person. Further tabs ask now and then instead. A tab that nobody looks at has none, and without any the server does nothing for them. A reverse proxy has to pass `/api/editor/stream` on without collecting it first. Gesso asks nginx for that with `X-Accel-Buffering`.
- Publishing uses at most three threads and pictures at most four, and never more than there are cores.
- Pictures are decoded one after the other when the memory for them is short, and one that needs more than the budget is decoded alone. The largest, 24 megapixels in a file of 25 MB, reserves 471 MiB. To keep more memory for other programs, lower `--media-max-pixels` and `--media-max-bytes`: with 12000000 and 10485760 no picture reserves more than 221 MiB.
- If you set `--media-memory-mib` yourself, a picture that does not fit in it is refused. Gesso logs a warning at start when the two limits above allow such pictures.
- `--media-max-uploads 1` takes one upload at a time.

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
| 403 `cross-site request blocked` | `Origin` does not match `Host`, or another website loads or links to something that is only for the editor. See [Other websites](@/security.md#other-websites). |
| 401 on `/api/editor` | No valid session cookie, or it ended: 7 days after the sign-in or after 3 days without use, unless an owner chose other times. |
| Nobody can sign in with the identity provider | The reason is in the audit log under **Sign-in with the identity provider failed**. An owner who was chosen for it signs in with **Other ways to sign in**. If there is none, run `gesso reset-owner`. |
| 403 `not allowed` | The role lacks the permission. See [Roles & review](@/governance.md). |
| 409 `approval_required` | The site requires approval before publishing. Send the change for review. |
| 429 with `Retry-After` | Token bucket empty, or login lockout. `/healthz` should still work. |
| 503 `busy` | Others kept the database busy for ten seconds. Nothing was changed: send it again. The editor does that by itself for edits, and a visitor gets the form back as it was filled in. |
| Log says saved secrets cannot be opened | The process runs with another `GESSO_SECRET`, or `secret.key` is missing. Start with the previous key or enter the secrets again. |
| A webhook does not arrive | Open **Settings → Connections → Webhooks → Deliveries** for the response or error of each attempt, then **Send again**. |
| 507 `no_room` | The pictures and files have reached `GESSO_STORAGE_LIMIT_MIB`. Delete some, or raise it. |
| 503 `read_only`, or visitors see a notice | The site is [closed](@/publish.md#close-the-site-for-a-while), in the settings or with `gesso switch`. |
| No email arrives | **Settings → Connections → Mail** lists failed messages with the error. Private and loopback mail servers are refused, except for the [mail of the server](@/deploy.md#mail-of-the-server). |
| AI prompt 422 about suggestions that wait | Keep or undo the AI suggestions on that page. |
| Publish slug refused | Reserved names (`index`, `media`, `con`, …) or invalid slug. |
| Scheduled page did not go live | Process was stopped (it publishes on restart if still due); nobody had approved it by then (schedule becomes `stale`); submitter lost publish permission. The submitter gets a notification with the reason. |
| "The live site was not updated" | The reason is in the message and in **Settings → Live site**. Usually a full disk or a folder the process may not write to. Fix it and choose **Try again**. |
| No sitemap, no canonical links | The site has no public address. Set it under **Settings** or with `GESSO_SITE_URL`. |
| Static export missing pages | Only **published** snapshots are written. Publish in the editor first. |
| Public API 404 | No site matches `GESSO_PUBLIC_SITE` / `Host`, or several sites exist and none match. |
| GraphQL `__schema` empty errors | Introspection is off unless `--graphql-introspection`. |
| Image 422 | Over `--media-max-bytes`, `--media-max-pixels`, or a memory budget that you set. |
| Forms collect nothing on the CDN | Hosted forms POST to the Gesso process, not the static folder. |

Logs use `tracing`. Set `RUST_LOG=gesso_server=debug` or `--log-level debug`. Secrets are redacted from `Debug`.

More failure modes: [Security](@/security.md), [Deploy](@/deploy.md).
