+++
title = "Deploy"
description = "Production Docker Compose, reverse proxies, static hosts, trusted headers, and environment variables."
+++

After you publish, Gesso serves the static site at `/` from `{data_dir}/public` (or `--public-dir`). One site is one process with one data directory. For a second site, start a second Gesso with its own directory, port and address.

Keep `/editor/` off the public internet unless a reverse proxy you control sits in front of it, with HTTPS and a matching `--origin` / `--rp-id`. You can also push that folder with **Settings → Deploy**.

The Docker image binds `0.0.0.0:4848`. Map the host port to `127.0.0.1` until a proxy you trust is in front.

Copy-paste recipes live in the repo under `deploy/`:

- [`deploy/docker-compose.yml`](https://github.com/gessocms/gessocms/blob/main/deploy/docker-compose.yml)
- [`deploy/Caddyfile`](https://github.com/gessocms/gessocms/blob/main/deploy/Caddyfile)
- [`deploy/nginx.conf`](https://github.com/gessocms/gessocms/blob/main/deploy/nginx.conf)

Files for Railway, Render, Fly, Coolify and CasaOS are in [`deploy/`](https://github.com/gessocms/gessocms/tree/main/deploy) too. Nobody has tried them yet. Read the notes there first, about addresses, disks and rights.

## Static site

`gesso publish --out dist` writes HTML, CSS, media, `robots.txt`, `404.html`, `sitemap.xml` when the site has a public address, and `_redirects` when there are old addresses. That folder is the public site. Do not reverse-proxy the editor port as if it were the homepage.

Hosts that honor Cloudflare/Netlify `_redirects` pick up the 301s automatically. Caddy and Nginx examples below serve the folder as files. After each publish, copy `dist/` to the public host (rsync, object storage, Pages, Netlify).

## Docker Compose

Pull a tagged image, or `build: .` from a clone. Persist `/data`. Keep the root filesystem read-only.

```yaml
# compose.yaml
services:
  gesso:
    image: ghcr.io/gessocms/gessocms:latest
    read_only: true
    cap_drop: [ALL]
    security_opt: [no-new-privileges:true]
    user: "65532:65532"
    ports:
      - "127.0.0.1:4848:4848"
    environment:
      GESSO_ADDR: "0.0.0.0:4848"
      GESSO_DATA_DIR: /data
      GESSO_ORIGIN: "https://cms.example.com"
      GESSO_RP_ID: example.com
      # The proxy reaches the container through the Docker network, so Gesso
      # sees a private address, not 127.0.0.1.
      GESSO_TRUSTED_PROXY: "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,127.0.0.1"
      GESSO_SECRET: "${GESSO_SECRET}"
      GESSO_METRICS_TOKEN: "${GESSO_METRICS_TOKEN}"
    volumes:
      - gesso-data:/data
    restart: unless-stopped

volumes:
  gesso-data:
```

`GESSO_SECRET` (at least 16 characters) encrypts the passwords, API keys and two-step sign-in secrets saved in the database. If you leave it out, Gesso generates a key at `/data/secret.key`. `GESSO_METRICS_TOKEN` must be at least 16 characters if you scrape `GET /metrics` from a non-loopback peer. Generate them and keep them out of git:

```sh
export GESSO_SECRET="$(openssl rand -base64 24)"
export GESSO_METRICS_TOKEN="$(openssl rand -base64 24)"
docker compose -f deploy/docker-compose.yml up -d
```

The image already sets `HOME`, `TMPDIR`, and `SQLITE_TMPDIR` to `/data` so SQLite temp files work with a read-only root.

## Trusted proxy headers

Gesso keys rate limits and lockout by client IP. It reads `X-Forwarded-For` **only** when the TCP peer matches `--trusted-proxy` / `GESSO_TRUSTED_PROXY`. That value is a comma-separated list of IPs and CIDR ranges (for example `10.0.0.0/8,172.16.0.0/12,127.0.0.1`). It uses the **last** hop in that header (the address the proxy itself appended). If the flag is unset or does not include the proxy, every visitor shares one bucket; Gesso logs a warning, once, the first time it ignores the header.

Put one proxy hop in front of Gesso, or name the CIDR ranges those hops use:

- Proxy on the same host, connecting to `127.0.0.1:4848` → `GESSO_TRUSTED_PROXY=127.0.0.1`
- Proxy on the host or in another container, Gesso in Docker → the peer is a Docker network address: `GESSO_TRUSTED_PROXY=172.16.0.0/12`, or all private ranges as in the compose file above
- Several private hops → `GESSO_TRUSTED_PROXY=10.0.0.0/8,172.16.0.0/12,192.168.0.0/16`
- IPv6 clients are rate-limited by `/64`

Do not point this at an untrusted hop. Spoofed `X-Forwarded-For` is ignored unless the peer matches.

## Caddy

Caddy terminates TLS and reverse-proxies the editor. Put the `gesso` process on loopback. A ready file is `deploy/Caddyfile`.

```caddy
cms.example.com {
  encode zstd gzip
  reverse_proxy 127.0.0.1:4848
}
```

Caddy sets `X-Forwarded-For` and `X-Forwarded-Proto`. Run Gesso with:

```
--addr 127.0.0.1:4848
--origin https://cms.example.com
--rp-id example.com
--trusted-proxy 127.0.0.1
```

`--rp-id` must be the origin host or a parent domain of it (`example.com` is valid for `cms.example.com`). `--origin` must be `https://…` with no path. The editor answers only to that host name, so the proxy must pass `Host` on unchanged (Caddy does; the Nginx example below sets it). First-run owner setup then requires `GESSO_SETUP_TOKEN` or the one-time token printed at startup, because the origin is not localhost even though the process binds loopback.

Serve the **published** site from the export folder, not from this proxy:

```caddy
example.com {
  root * /var/www/gesso
  import /etc/caddy/gesso-headers.caddy
  header /media/* Cache-Control "public, max-age=31536000, immutable"

  # Files for the web server, not for visitors.
  @internal path /_headers /_redirects /.gesso-* *.br *.gz
  handle @internal {
    error 404
  }

  # Page views and Web Vitals, when they are turned on in Gesso.
  handle /metrics/* {
    reverse_proxy 127.0.0.1:4848
  }
  handle {
    try_files {path} {path}/index.html {path}.html
    # Uses the .br and .gz files the publish wrote.
    file_server {
      precompressed br gzip
    }
  }
  handle_errors {
    rewrite * /404.html
    file_server
  }
}
```

### Security headers and compression

Each site gets its own Content-Security-Policy, worked out from what its pages use: the video and map players, the web font, the analytics services and the form address. A site that uses none of them allows nothing from outside. Gesso sends the policy itself when it serves the site at `/`. Everywhere else it comes from the `_headers` file in the published folder:

- **Cloudflare Pages and Netlify** read `_headers` by themselves, from the deploy adapters and from an uploaded folder.
- **Caddy and nginx** do not. Run the `sed` command at the top of the public-site block in `deploy/Caddyfile` or `deploy/nginx.conf` after a publish that adds an embed, a font or an analytics service, and reload. For nginx:

```sh
sed -n '/^\/\*$/,/^\/media/ s/^  \([^:]*\): \(.*\)$/add_header \1 "\2" always;/p' \
  /var/www/gesso/_headers > /etc/nginx/gesso-headers.conf
nginx -s reload
```

- **S3 and R2** cannot attach these headers to a bucket. Set them on the CDN in front.

HTML, CSS, SVG, XML, JSON and scripts are compressed when you publish. The `.br` and `.gz` files next to them are for web servers that send precompressed files, as both examples do. The ZIP download and the deploy adapters leave them out, because hosts compress for themselves.

If you use Cloudflare-style `_redirects` from `gesso publish`, configure 301s on the public host separately unless that host honors `_redirects`.

## Editor deploys

Owners set up hosts under **Settings → Deploy**. Tokens are encrypted like every other [saved secret](@/security.md#secrets-at-rest). **Deploy now** sends the published site. **Deploy whenever the live site changes** does it by itself after each update that changed a file. When it is off, the card of the host and the message after publishing say that the host still has the previous version.

A deploy sends only files the host does not have yet, several at a time, and shows how many are left. Busy hosts and broken connections are retried. When something fails, the card says what to check. A deploy that was interrupted by a restart is reported as failed, and the next one carries on from the files that did arrive.

| Host | What you enter | Limits of the host |
| --- | --- | --- |
| **Cloudflare Pages** | API token with the permission *Cloudflare Pages: Edit*, account ID, project name | 25 MiB per file. 20,000 files, or what your plan allows. 2,000 redirects. |
| **Cloudflare Workers** | API token with the permission *Workers Scripts: Edit*, account ID, name of the Worker. For large files an R2 bucket with an access key and a secret key | 25 MiB per file, larger ones go to the bucket. 20,000 files on the free plan, 100,000 on paid ones. 2,000 redirects. |
| **Netlify** | Personal access token, project ID | 54,000 files in one folder. |
| **S3 / Cloudflare R2** | Endpoint, bucket, region, access key, secret key, optional folder | None that a site reaches. |
| **Webhook** | HTTPS address, optional bearer token | Your build decides (Vercel, GitHub Actions, custom CI). |

Gesso adds no limit of its own. If a site is over one of these, the message names the limit and the file.

Files that left the site are removed from the bucket. With a folder set, that folder belongs to Gesso and everything else in it is removed. Without one, Gesso only removes files it sent itself. Images are sent with a one year cache lifetime because their names change with their content. Pages are always checked again.

Private and metadata IP addresses are refused for the S3 endpoint and the webhook.

### Cloudflare Workers

The Worker serves the site from Cloudflare's network as static files, and sends large files from R2. Gesso writes the Worker; there is nothing to build.

1. In Cloudflare, make an API token with the permission *Workers Scripts: Edit* for your account.
2. If the site has films or files over 25 MiB, make an R2 bucket for them, and an R2 API token with *Object Read & Write* for that bucket. Leave the bucket private: visitors get the files through the Worker, at the same addresses as before. They can skip around in a film.
3. Enter it all under **Settings → Site → Deploy → Cloudflare Workers** and choose **Deploy now**.
4. In Cloudflare, give the Worker an address under **Domains & Routes**. Gesso does not touch your domains. Then enter that address as the public address under **Settings → Site**.

Forms and page views do not run on Cloudflare. The pages send them to the address of the editor (`GESSO_ORIGIN`), so visitors have to be able to reach that server, and Gesso accepts page views only from the public address in the settings. Search on the site is a file and needs nothing.

When a site does not fit, the deploy stops before anything changes and says what is in the way: the file that is too large and that a bucket would take it, how many files there are and how many the plan allows, or that the pages load things from more other services than fit into one rule. Of old addresses, the newest 2,000 are sent.

The webhook address is stored encrypted and shown as the host and its last four characters. Leave the field as it is to keep the address, or enter a whole new one.

## Nginx

A ready file is `deploy/nginx.conf`.

```nginx
server {
    listen 443 ssl http2;
    server_name cms.example.com;

    ssl_certificate     /etc/ssl/certs/cms.example.com.pem;
    ssl_certificate_key /etc/ssl/private/cms.example.com.key;

    client_max_body_size 210m;
    # Uploads go straight to Gesso, which writes them to its own disk.
    proxy_request_buffering off;

    location / {
        proxy_pass http://127.0.0.1:4848;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_read_timeout 75s;
    }
}
```

Public site from the export folder:

```nginx
server {
    listen 443 ssl http2;
    server_name example.com;

    ssl_certificate     /etc/ssl/certs/example.com.pem;
    ssl_certificate_key /etc/ssl/private/example.com.key;

    root /var/www/gesso;
    error_page 404 /404.html;
    include /etc/nginx/gesso-headers.conf;

    # Send the .gz files the publish wrote. With the ngx_brotli module, add
    # `brotli_static on;` for the .br files.
    gzip_static on;
    gzip_vary on;

    location / {
        try_files $uri $uri/index.html $uri.html =404;
    }

    # An add_header here replaces the inherited ones, so include them again.
    location /media/ {
        include /etc/nginx/gesso-headers.conf;
        add_header Cache-Control "public, max-age=31536000, immutable";
        try_files $uri =404;
    }

    # Files for the web server, not for visitors.
    location ~ (^/_headers$|^/_redirects$|^/\.gesso-|\.br$|\.gz$) {
        return 404;
    }

    # Page views and Web Vitals, when they are turned on in Gesso.
    location /metrics/ {
        proxy_pass http://127.0.0.1:4848;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

`client_max_body_size` must exceed the largest file the media library takes (`GESSO_MEDIA_MAX_AV_BYTES`, default 200 MiB) plus multipart overhead. The AI prompt route can take up to 75 seconds; keep `proxy_read_timeout` at least that high if you use the AI tab.

## Cloudflare Tunnel

Run `cloudflared` on the same host as Gesso, pointing a public hostname at `http://127.0.0.1:4848`. Set `GESSO_ORIGIN` to the public `https://` hostname and `GESSO_RP_ID` to its registrable domain. Set `GESSO_TRUSTED_PROXY=127.0.0.1` so Gesso reads the last `X-Forwarded-For` hop that cloudflared sends.

The session cookie is `__Host-gesso_session`: `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`. Browsers require HTTPS (or localhost). A tunnel that serves HTTP will not keep people signed in.

Do not put the editor hostname on the same public origin as the static site unless you intend every visitor to reach the CMS process.

## Cloudflare Pages and Netlify

Upload the `gesso publish` folder. `_redirects` and `_headers` in that folder are for hosts that implement the Netlify-style format (Cloudflare Pages included). Other CDNs need equivalent 301 rules and response headers.

The files of the media library are named after their content. `_headers` also gives each linked document the name it has in the library, so a visitor saves `Price list.docx` and not a row of digits. It holds up to 90 of these rules, as hosts limit how many they read. A server that does not read the file, such as nginx, Caddy or an S3 bucket, offers the document under its long name. Cloudflare Pages takes no file above 25 MiB; put larger videos on another host.

Workers take the same files, without the folder: see [Editor deploys](#cloudflare-workers).

## Mail of the server

Set these to let every site send mail without settings of its own. It is used for notifications and for links to a [new password](@/auth.md#lost-access).

```sh
GESSO_MAIL_FROM=cms@example.com
GESSO_SMTP_HOST=mail.example.com
GESSO_SMTP_USERNAME=cms@example.com
GESSO_SMTP_PASSWORD=...
```

Or `GESSO_RESEND_API_KEY` in place of the SMTP lines. Unlike a mail server entered in the editor, this one may be on the same machine or in a private network, and `GESSO_SMTP_PLAIN=true` allows it without encryption there. The editor shows the owner only the address mail comes from. What an owner enters under **Settings → Connections → Mail** comes first, and they can turn mail off.

## Environment variables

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
| `--metrics-token` | `GESSO_METRICS_TOKEN` | unset | Shared secret for `GET /metrics`. At least 16 characters when set. Never logged. Direct loopback scrapes (no forwarded-client headers) and owner sessions also work. |
| `--rp-id` | `GESSO_RP_ID` | `localhost` | WebAuthn relying-party ID for optional passkeys. Never taken from request headers. |
| `--origin` | `GESSO_ORIGIN` | `http://localhost:4848` | Exact browser origin. `https` except localhost. No path. The editor answers only to this host name and to loopback names. When unset, the port follows a loopback `--addr`. |
| `--media-max-bytes` | `GESSO_MEDIA_MAX_BYTES` | `26214400` | Largest image, in bytes. All three limits hold while a file is still arriving. |
| `--media-max-document-bytes` | `GESSO_MEDIA_MAX_DOCUMENT_BYTES` | `52428800` | Largest document. |
| `--media-max-av-bytes` | `GESSO_MEDIA_MAX_AV_BYTES` | `209715200` | Largest audio or video file. Raise the body limit of a proxy with it. |
| `--media-max-pixels` | `GESSO_MEDIA_MAX_PIXELS` | `24000000` | Width × height (GIF frames summed). |
| `--media-max-uploads` | `GESSO_MEDIA_MAX_UPLOADS` | `4` | Concurrent uploads. Others get 503 + `Retry-After`. |
| `--media-memory-mib` | `GESSO_MEDIA_MEMORY_MIB` | `512`, or half of the memory when that is less | Shared decode memory budget. |
| `--secret` | `GESSO_SECRET` | `{data_dir}/secret.key` | Encrypts saved mail passwords, webhook secrets, deploy credentials, AI keys, the client secret of the identity provider and two-step sign-in secrets. At least 16 characters. Never logged. When unset, a random key is generated on first start. See [Security](@/security.md#secrets-at-rest). |
| `--setup-token` | `GESSO_SETUP_TOKEN` | unset | Required to create the first owner when set. At least 16 characters. Never logged. When unset, Gesso prints one at startup. A browser on the same computer does not need it if the process binds loopback **and** `--origin` is localhost. |
| `--mail-from` | `GESSO_MAIL_FROM` | unset | Address that mail of this server comes from. Needs one of the next two. See [Mail of the server](#mail-of-the-server). |
| `--smtp-host` / `--smtp-port` | `GESSO_SMTP_HOST` / `GESSO_SMTP_PORT` | unset / `587` | 465 is TLS from the start, any other port STARTTLS. |
| `--resend-api-key` | `GESSO_RESEND_API_KEY` | unset | Resend in place of SMTP. Never logged. |
| `--smtp-username` / `--smtp-password` | `GESSO_SMTP_USERNAME` / `GESSO_SMTP_PASSWORD` | unset | Never logged. Prefer the variables: others on the machine can read a command line. |
| `--smtp-plain` | `GESSO_SMTP_PLAIN` | off | No encryption, only for a server on this machine or in a private network. |
| `--storage-limit-mib` | `GESSO_STORAGE_LIMIT_MIB` | unset | Most that pictures and files may take together. See [Limits](@/operations.md#limits). |
| `--backups-keep` | `GESSO_BACKUPS_KEEP` | `20` | How many backups made in the editor stay on the server. |
| `--backup-max-age-hours` | `GESSO_BACKUP_MAX_AGE_HOURS` | unset | `/healthz/details` reports a problem when the last backup is older. |
| `--source-url` | `GESSO_SOURCE_URL` | the Gesso repository | Where people get the source of the Gesso that runs here. **Account** links to it. Set it when you run a changed version: the AGPL asks you to offer its source. |
| `--ai-test-base-url` | `GESSO_AI_TEST_BASE_URL` | unset | Test-only loopback provider origin. HTTP cannot set it. |
| `--addon-hosts` | `GESSO_ADDON_HOSTS` | any public host | Hosts that [add-ons](@/addons.md) may be loaded from, separated by commas, or `none`. |
| `--no-addon-programs` | `GESSO_NO_ADDON_PROGRAMS` | off | Never run the program of an add-on, whatever an owner allows. |
| `--allow-local-ai` | `GESSO_ALLOW_LOCAL_AI` | off | Allow custom OpenAI-compatible endpoints on loopback or LAN (Ollama, vLLM). Metadata stays blocked. HTTP cannot set it. |
| `--brand-local` | `GESSO_BRAND_LOCAL` | off | Allow a [head office and its locations](@/brand-network.md) to reach each other on loopback or a private network, also without https. HTTP requests cannot set it. |
| `--allow-local-sso` | `GESSO_ALLOW_LOCAL_SSO` | off | Allow an identity provider on loopback or a private network, such as Keycloak on the LAN. Plain HTTP only on loopback. HTTP requests cannot set it. |
| `--public-rate-limit-burst` | `GESSO_PUBLIC_RATE_LIMIT_BURST` | `60` | Public REST + GraphQL bucket, separate from the editor. |
| `--public-rate-limit-refill` | `GESSO_PUBLIC_RATE_LIMIT_REFILL` | `10` | Public tokens per second. |
| `--graphql-introspection` | `GESSO_GRAPHQL_INTROSPECTION` | off | Serves `__schema` / `__type`. Off in production. |
| `--public-site` | `GESSO_PUBLIC_SITE` | unset | Site id or domain for `/api/v1` and `/graphql`. Else `Host`, else the only site. |
| `--public-cache-mib` | `GESSO_PUBLIC_CACHE_MIB` | `8` | Most memory for answers of the public API that are [still right](@/operations.md#performance). |
| `--public-concurrency` | `GESSO_PUBLIC_CONCURRENCY` | half of the cores, 2 to 4 | Public API answers worked out at once, at most 16. Others wait about 500 ms, then get 503. Free places are [shared between addresses](@/operations.md#performance). |
| `--site-url` | `GESSO_SITE_URL` | unset | Public address of the site, used until an owner sets one under **Settings**. Canonical URLs, sitemap, robots, feeds. |
| *(publish)* `--base-url` | — | Settings, else `GESSO_SITE_URL`, else `https://{domain}` | Address for one export. |
| `--demo` | `GESSO_DEMO` | off | A public demo instead of your site, see below. The variable takes `true` or `false`. |
| `--healthcheck` | — | off | Probe `/healthz` and exit. Not an env var. |
| — | `RUST_LOG` | unset | Overrides `--log-level` when set. |

`gesso publish` also takes `--out` (required), `--site` (id or domain when several sites exist), and `--pretty`.

## A public demo

`gesso --demo` lets anybody try Gesso without an account. Whoever opens `/demo` gets a copy of a flower shop for themselves and lands on its page with the prices.

```sh
gesso --demo --data-dir ./demo --origin https://demo.example.com --rp-id demo.example.com
```

- **Everybody has a copy of their own.** Nobody sees what somebody else wrote. Pages, pictures and feeds of a copy are shown to its visitor only, are marked `noindex` and `private`, and answer nobody else.
- **A copy is deleted after an hour**, or when nobody used it for 20 minutes. When the demo is full, a copy that nobody used for five minutes makes room. Signing out deletes it at once.
- **When there is no place**, `/demo` says so, when to try again, and links to the installation.
- **Your own site is not touched.** The demo works in a folder of its own, `{data_dir}/demo`, and removes it. `--database-url` and `--public-dir` are refused.
- **Nothing leaves the computer.** No mail, webhooks, deploys, AI, feeds or imports. Gesso opens no connection to another computer at all.
- **Nothing comes in from outside.** Public forms take no answers. Invitations, AI apps and keys, preview links, passwords, passkeys, two-step sign-in and an identity provider are switched off. The screens say so. Every address that the demo does not know is refused.
- **Pictures only.** Documents, audio, video, templates and tables are refused.
- **Visitors are editors** who may change the design. They cannot change settings, people or the custom code of a site.
- **Set `--trusted-proxy` behind a proxy.** Without it all visitors count as one address and share its limits.
- **Do not cache it in a CDN.** A rule that caches everything would show pages of one visitor to others.
- **Pages load nothing from other sites**, except embedded videos, maps and calendars.
- **It is idle while nobody is there.** Timers start with the first copy and stop with the last.
- The copies are gone when the program stops.

| Limit | One copy | One address | One IPv6 /48 | All |
| --- | --- | --- | --- | --- |
| Copies at the same time | | 30 | 60 | 250 |
| Sent, and written into the database, in one hour | 16 MiB | 48 MiB | 64 MiB | |
| Database | 16 MiB | | | |
| Folder | 64 MiB | | | 2 GiB |
| Published site | 32 MiB | | | |
| Memory | | | | what a container or the computer has, without an eighth and the room for one picture |

With IPv6, a /56 counts as one address. The button on `/demo` works ten times in a row for one address, then once a second. All other requests: 1,500 in a row, then 150 a second. Pictures can have 5 MiB and 12.5 megapixels, enough for a photo of 4032 × 3024, and the largest are read one after the other, for all copies together. No new copy is made while the disk has less than 256 MiB free. The memory limit works on Linux.

Production hardening: [Security](@/security.md). Next: [First site](@/first-site.md) after the process is reachable at `--origin`.
