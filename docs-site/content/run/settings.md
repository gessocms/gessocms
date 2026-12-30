+++
title = "All settings of the server"
description = "Every flag and every variable, with its default."
weight = 60
[extra]
group = "The server"
+++

A setting is a flag, such as `--addr`, or a variable, such as `GESSO_ADDR`. The flag comes first. `gesso --help` shows the same list.

Flags and env vars are equivalent unless noted. The Docker image sets the first two plus `HOME`, `TMPDIR`, and `SQLITE_TMPDIR`.

| Flag | Env | Default | Notes |
| --- | --- | --- | --- |
| `--addr` | `GESSO_ADDR` | `127.0.0.1:4848` | Docker image: `0.0.0.0:4848`. |
| `--data-dir` | `GESSO_DATA_DIR` | `./data` | Docker image: `/data`. Holds `gesso.db`, `uploads/`, `media/`, `public/`. |
| `--public-dir` | `GESSO_PUBLIC_DIR` | `{data_dir}/public` | Built HTML served at `/`. Must be writable, and empty or made by Gesso; otherwise Gesso does not start. |
| `--database-url` | `GESSO_DATABASE_URL` | `{data_dir}/gesso.db` | Only for a database outside the data directory. |
| `--log-level` | `GESSO_LOG_LEVEL` | `info` | Used when `RUST_LOG` is unset. Example: `gesso_server=debug`. |
| `--log-format` | `GESSO_LOG_FORMAT` | `text` | `json` writes one object per line. Logs go to stderr. |
| `--rate-limit-burst` | `GESSO_RATE_LIMIT_BURST` | `120` | Requests an IP can make at once to the editor and sign-in. The editor's own files have a separate bucket with the site's numbers below. |
| `--rate-limit-refill` | `GESSO_RATE_LIMIT_REFILL` | `30` | Tokens added per IP per second. |
| `--site-rate-limit-burst` | `GESSO_SITE_RATE_LIMIT_BURST` | `4000` | Published pages, media and hosted forms, per IP. Separate from the editor. |
| `--site-rate-limit-refill` | `GESSO_SITE_RATE_LIMIT_REFILL` | `1000` | Tokens added per IP per second for the published site. |
| `--trusted-proxy` | `GESSO_TRUSTED_PROXY` | unset | Comma-separated IPs and CIDR ranges allowed to set `X-Forwarded-For`. |
| `--metrics-token` | `GESSO_METRICS_TOKEN` | unset | Shared secret for `GET /metrics` and `GET /healthz/details`. At least 16 characters when set. Never logged. Direct loopback scrapes (no forwarded-client headers) that ask for `localhost`, a loopback address or the host of `GESSO_ORIGIN`, and sessions of people who may change the settings also work. |
| `--rp-id` | `GESSO_RP_ID` | `localhost` | WebAuthn relying-party ID for optional passkeys. Never taken from request headers. |
| `--origin` | `GESSO_ORIGIN` | `http://localhost:4848` | Exact browser origin. `https` except localhost. No path. The editor answers only to this host name and to loopback names. When unset, the port follows a loopback `--addr`. |
| `--media-max-bytes` | `GESSO_MEDIA_MAX_BYTES` | `26214400` | Largest image, in bytes. All three limits hold while a file is still arriving. |
| `--media-max-document-bytes` | `GESSO_MEDIA_MAX_DOCUMENT_BYTES` | `52428800` | Largest document. |
| `--media-max-av-bytes` | `GESSO_MEDIA_MAX_AV_BYTES` | `209715200` | Largest audio or video file. Raise the body limit of a proxy with it. |
| `--media-max-pixels` | `GESSO_MEDIA_MAX_PIXELS` | `24000000` | Width × height (GIF frames summed). A JPEG can have four times as many and is made smaller while it is read. |
| `--media-max-uploads` | `GESSO_MEDIA_MAX_UPLOADS` | `4` | Concurrent uploads. Others get 503 + `Retry-After`. |
| `--media-memory-mib` | `GESSO_MEDIA_MEMORY_MIB` | `512`, or half of the memory when that is less | Shared decode memory budget. |
| `--secret` | `GESSO_SECRET` | `{data_dir}/secret.key` | Encrypts saved mail passwords, webhook secrets, deploy credentials, AI keys, the client secret of the identity provider and two-step sign-in secrets. At least 16 characters. Never logged. When unset, a random key is generated on first start. See [Security](@/run/security.md#secrets-at-rest). |
| `--setup-token` | `GESSO_SETUP_TOKEN` | unset | Required to create the first owner when set. At least 16 characters. Never logged. When unset, Gesso prints one at startup. A browser on the same computer does not need it if the process binds loopback **and** `--origin` is localhost. |
| `--mail-from` | `GESSO_MAIL_FROM` | unset | Address that mail of this server comes from. Needs one of the next two. See [Let the site send mail](@/run/mail.md#for-whoever-runs-the-server). |
| `--smtp-host` / `--smtp-port` | `GESSO_SMTP_HOST` / `GESSO_SMTP_PORT` | unset / `587` | 465 is TLS from the start, any other port STARTTLS. |
| `--resend-api-key` | `GESSO_RESEND_API_KEY` | unset | Resend in place of SMTP. Never logged. |
| `--smtp-username` / `--smtp-password` | `GESSO_SMTP_USERNAME` / `GESSO_SMTP_PASSWORD` | unset | Never logged. Prefer the variables: others on the machine can read a command line. |
| `--smtp-plain` | `GESSO_SMTP_PLAIN` | off | No encryption, only for a server on this machine or in a private network. |
| `--storage-limit-mib` | `GESSO_STORAGE_LIMIT_MIB` | unset | Most that pictures and files may take together. See [Limits](@/run/monitor.md#limits). |
| `--backups-keep` | `GESSO_BACKUPS_KEEP` | `20` | How many backups made in the editor stay on the server. Those that Gesso makes at night are not counted. |
| `--no-nightly-backups` | `GESSO_NO_NIGHTLY_BACKUPS` | off | Makes no [backups by itself](@/run/backup.md#every-night-by-itself). |
| `--backup-max-age-hours` | `GESSO_BACKUP_MAX_AGE_HOURS` | unset | `/healthz/details` reports a problem when a change has been in no backup for longer, or the last backup is older if Gesso makes none by itself. |
| `--source-url` | `GESSO_SOURCE_URL` | the Gesso repository | Where people get the source of the Gesso that runs here. **Account** links to it. Set it when you run a changed version: the AGPL asks you to offer its source. |
| `--ai-test-base-url` | `GESSO_AI_TEST_BASE_URL` | unset | Test-only loopback provider origin. HTTP cannot set it. |
| `--addon-hosts` | `GESSO_ADDON_HOSTS` | any public host | Hosts that [add-ons](@/run/addons.md) may be loaded from, separated by commas, or `none`. |
| `--no-addon-programs` | `GESSO_NO_ADDON_PROGRAMS` | off | Never run the program of an add-on, whatever an owner allows. |
| `--allow-local-ai` | `GESSO_ALLOW_LOCAL_AI` | off | Allow custom OpenAI-compatible endpoints on loopback or LAN (Ollama, vLLM). Metadata stays blocked. HTTP cannot set it. |
| `--brand-local` | `GESSO_BRAND_LOCAL` | off | Allow a [head office and its locations](@/run/brand-network.md) to reach each other on loopback or a private network, also without https. HTTP requests cannot set it. |
| `--allow-local-sso` | `GESSO_ALLOW_LOCAL_SSO` | off | Allow an identity provider on loopback or a private network, such as Keycloak on the LAN, and the same for [other sites](@/run/agency.md). Plain HTTP only on loopback. HTTP requests cannot set it. |
| `--public-rate-limit-burst` | `GESSO_PUBLIC_RATE_LIMIT_BURST` | `60` | Public REST + GraphQL bucket, separate from the editor. |
| `--public-rate-limit-refill` | `GESSO_PUBLIC_RATE_LIMIT_REFILL` | `10` | Public tokens per second. |
| `--graphql-introspection` | `GESSO_GRAPHQL_INTROSPECTION` | off | Serves `__schema` / `__type`. Off in production. |
| `--public-site` | `GESSO_PUBLIC_SITE` | unset | Site id or domain for `/api/v1` and `/graphql`. Else `Host`, else the only site. |
| `--public-cache-mib` | `GESSO_PUBLIC_CACHE_MIB` | `8` | Most memory for answers of the public API that are [still right](@/run/monitor.md#performance). |
| `--public-concurrency` | `GESSO_PUBLIC_CONCURRENCY` | half of the cores, 2 to 4 | Public API answers worked out at once, at most 16. Others wait about 500 ms, then get 503. Free places are [shared between addresses](@/run/monitor.md#performance). |
| `--site-url` | `GESSO_SITE_URL` | unset | Public address of the site, used until an owner sets one under **Settings**. Canonical URLs, sitemap, robots, feeds. |
| *(publish)* `--base-url` | — | Settings, else `GESSO_SITE_URL`, else `https://{domain}` | Address for one export. |
| `--demo` | `GESSO_DEMO` | off | A [public demo](@/run/demo.md) instead of your site. The variable takes `true` or `false`. |
| `--playground` | `GESSO_PLAYGROUND` | off | A [public playground](@/run/playground.md): one locked-down site, no uploads. Cannot be used with `--demo`. |
| `--playground-starter` | `GESSO_PLAYGROUND_STARTER` | `local-business` | Starter the playground builds on first start. |
| — | `GESSO_PLAYGROUND_AI_KEY` | unset | Optional server-side AI key for the playground. Unset leaves AI off. |
| `--healthcheck` | — | off | Probe `/healthz` and exit. Not an env var. |
| — | `RUST_LOG` | unset | Overrides `--log-level` when set. |
| — | `TOKIO_WORKER_THREADS` | 2, or 1 on one core | Threads that take requests and send answers. See [Performance](@/run/monitor.md#performance). |

`gesso publish` also takes `--out` (required), `--site` (id or domain when several sites exist), and `--pretty`.

## Commands

Without a subcommand, `gesso` serves the editor and APIs. `gesso --version` prints the crate version. `gesso --healthcheck` GETs `/healthz` on loopback and exits 0 only if the body is `ok`. That flag is **not** an environment variable: setting one would make the main process exit instead of serve.

| Command | Does |
| --- | --- |
| `gesso publish --out <dir>` | Writes the static site. See [Publish, and see what is online](@/write/publish.md). |
| `gesso backup [--out <file>]` | Writes the database and media to one archive. Works while Gesso runs. A file that is there is not replaced. For [every night](@/run/backup.md#to-another-computer-with-a-scheduler) there is `--dir <folder> --keep <count>`: each file has the date in its name, and only the newest stay. |
| `gesso export [--out <file>]` | Writes all content and files to one ZIP, as Markdown and as JSON, for another system. Works while Gesso runs. `--site` as for `publish`. See [Take your content with you](@/run/take-along.md). |
| `gesso restore [--yes] <file>` | Puts a backup in place and keeps what was there. See [Back up and restore](@/run/backup.md#what-a-backup-holds). |
| `gesso switch --read-only on --offline on` | Closes the site to changes or to visitors, and ends that again with `off`. What an owner closed in the settings stays closed, and the command tells you. Works while Gesso runs. See [Close or delete the site](@/run/close.md#what-the-switches-do). |
| `gesso mcp [--url <address>]` | Connects a desktop AI app on this computer to the Gesso that runs. See [Work with Claude or ChatGPT](@/write/claude.md). |
| `gesso erase [--yes]` | Deletes the site, its files, all people, the key and the backups in the data directory. See [Close or delete the site](@/run/close.md#delete-everything). |
| `gesso content <ls\|get\|set\|publish>` | Reads and writes pages and items of a site with an API key. See [Work from the command line](@/build/command-line.md). |
| `gesso schema <pull\|push>` | Keeps the content types of a site in a file. See [Work from the command line](@/build/command-line.md). |
| `gesso media upload <file>` | Sends a file to the media library. See [Work from the command line](@/build/command-line.md). |
| `gesso promote [<name>…]` | Compares two sites and brings pages, menu and design from one to the other. `gesso promote undo <id>` takes that back. See [Try out changes first](@/build/staging.md). |
| `gesso types [--out <file>]` | Writes TypeScript types of your content types. See [Work from the command line](@/build/command-line.md#types). |
| `gesso addon <folder or file>` | Checks an add-on, makes one file of it and prints its SHA-256. See [Write an extension](@/build/extension.md#the-folder). |
| `gesso import <file>` | Shows what is in an export of another system, and imports it after a yes. Gesso must not be running. See [All about importing](@/run/import.md#from-the-command-line). |
| `gesso join <invitation>` | Makes this empty website one of a head office. See [One brand, many websites](@/run/brand-network.md#connect). |
| `gesso reset-owner [--user <email>]` | Prints a one-time link for a locked-out owner. See [Get back into your account](@/run/lost-access.md#good-to-know). |

Every server flag except `--healthcheck` also has a `GESSO_*` environment variable. The tables above list them all.
