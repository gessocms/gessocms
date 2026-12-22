+++
title = "Deploy"
description = "Production Docker Compose, reverse proxies, static hosts, trusted headers, and environment variables."
+++

After you publish, Gesso serves the static site at `/` from `{data_dir}/public` (or `--public-dir`). Keep `/editor/` off the public internet unless a reverse proxy you control sits in front of it, with HTTPS and a matching `--origin` / `--rp-id`. You can also push that folder with **Site settings → Deploy**.

The Docker image binds `0.0.0.0:4848`. Map the host port to `127.0.0.1` until a proxy you trust is in front.

Copy-paste recipes live in the repo under `deploy/`:

- [`deploy/docker-compose.yml`](https://github.com/gessocms/gessocms/blob/main/deploy/docker-compose.yml)
- [`deploy/Caddyfile`](https://github.com/gessocms/gessocms/blob/main/deploy/Caddyfile)
- [`deploy/nginx.conf`](https://github.com/gessocms/gessocms/blob/main/deploy/nginx.conf)

## Static site

`gesso publish --out dist` writes HTML, CSS, media, `sitemap.xml`, `robots.txt`, `404.html`, and `_redirects` when old slugs exist. That folder is the public site. Do not reverse-proxy the editor port as if it were the homepage.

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
      GESSO_DATABASE_URL: sqlite:///data/gesso.db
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

`GESSO_SECRET` must be at least 16 characters if you want stored AI keys or deploy tokens. `GESSO_METRICS_TOKEN` must be at least 16 characters if you scrape `GET /metrics` from a non-loopback peer. Generate them and keep them out of git:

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

`--rp-id` must be the origin host or a parent domain of it (`example.com` is valid for `cms.example.com`). `--origin` must be `https://…` with no path. First-run owner setup then requires `GESSO_SETUP_TOKEN` or the one-time token printed at startup, because the origin is not localhost even though the process binds loopback.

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

Owners configure adapters under **Site settings**. Tokens are stored as AEAD ciphertext using `GESSO_SECRET`, the same construction as AI keys. **Deploy now** packs the published public directory and uploads it. **Auto-deploy on publish** runs after a successful managed export.

- **Cloudflare Pages:** API token, account ID, project (or Workers script name used as the Pages project).
- **Netlify:** personal access token and site ID (zip deploy).
- **S3 / Cloudflare R2:** endpoint, bucket, access key, secret key, optional prefix. Stale objects are deleted only when a prefix is set; an empty prefix uploads without listing or pruning the rest of the bucket.
- **Webhook:** HTTPS POST to a trigger URL (Vercel, GitHub Actions, custom CI). Private and metadata IPs are rejected.

## Nginx

A ready file is `deploy/nginx.conf`.

```nginx
server {
    listen 443 ssl http2;
    server_name cms.example.com;

    ssl_certificate     /etc/ssl/certs/cms.example.com.pem;
    ssl_certificate_key /etc/ssl/private/cms.example.com.key;

    client_max_body_size 12m;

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

`client_max_body_size` must exceed the media cap (`GESSO_MEDIA_MAX_BYTES`, default 10 MiB) plus multipart overhead. The AI prompt route can take up to 75 seconds; keep `proxy_read_timeout` at least that high if you use the AI tab.

## Cloudflare Tunnel

Run `cloudflared` on the same host as Gesso, pointing a public hostname at `http://127.0.0.1:4848`. Set `GESSO_ORIGIN` to the public `https://` hostname and `GESSO_RP_ID` to its registrable domain. Set `GESSO_TRUSTED_PROXY=127.0.0.1` so Gesso reads the last `X-Forwarded-For` hop that cloudflared sends.

The session cookie is `__Host-gesso_session`: `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`. Browsers require HTTPS (or localhost). A tunnel that serves HTTP will not keep people signed in.

Do not put the editor hostname on the same public origin as the static site unless you intend every visitor to reach the CMS process.

## Cloudflare Pages and Netlify

Upload the `gesso publish` folder. `_redirects` and `_headers` in that folder are for hosts that implement the Netlify-style format (Cloudflare Pages included). Other CDNs need equivalent 301 rules and response headers.

## Environment variables

Flags and env vars are equivalent unless noted. The Docker image sets the first three plus `HOME`, `TMPDIR`, and `SQLITE_TMPDIR`.

| Flag | Env | Default | Notes |
| --- | --- | --- | --- |
| `--addr` | `GESSO_ADDR` | `127.0.0.1:4848` | Docker image: `0.0.0.0:4848`. |
| `--data-dir` | `GESSO_DATA_DIR` | `./data` | Docker image: `/data`. Holds `gesso.db`, `uploads/`, `media/`, `public/`. |
| `--public-dir` | `GESSO_PUBLIC_DIR` | `{data_dir}/public` | Built HTML served at `/`. |
| `--database-url` | `GESSO_DATABASE_URL` | `{data_dir}/gesso.db` | Docker image: `sqlite:///data/gesso.db`. |
| `--log-level` | `GESSO_LOG_LEVEL` | `info` | Used when `RUST_LOG` is unset. Example: `gesso_server=debug`. |
| `--rate-limit-burst` | `GESSO_RATE_LIMIT_BURST` | `120` | Requests an IP can make at once to the editor and sign-in. The editor's own scripts use a separate bucket with the same numbers. |
| `--rate-limit-refill` | `GESSO_RATE_LIMIT_REFILL` | `30` | Tokens added per IP per second. |
| `--site-rate-limit-burst` | `GESSO_SITE_RATE_LIMIT_BURST` | `4000` | Published pages, media and hosted forms, per IP. Separate from the editor. |
| `--site-rate-limit-refill` | `GESSO_SITE_RATE_LIMIT_REFILL` | `1000` | Tokens added per IP per second for the published site. |
| `--trusted-proxy` | `GESSO_TRUSTED_PROXY` | unset | Comma-separated IPs and CIDR ranges allowed to set `X-Forwarded-For`. |
| `--metrics-token` | `GESSO_METRICS_TOKEN` | unset | Shared secret for `GET /metrics`. At least 16 characters when set. Never logged. Direct loopback scrapes (no forwarded-client headers) and owner sessions also work. |
| `--rp-id` | `GESSO_RP_ID` | `localhost` | WebAuthn relying-party ID for optional passkeys. Never taken from request headers. |
| `--origin` | `GESSO_ORIGIN` | `http://localhost:4848` | Exact browser origin. `https` except localhost. No path. |
| `--media-max-bytes` | `GESSO_MEDIA_MAX_BYTES` | `10485760` | Upload cap in bytes, enforced while streaming. |
| `--media-max-pixels` | `GESSO_MEDIA_MAX_PIXELS` | `24000000` | Width × height (GIF frames summed). |
| `--media-max-uploads` | `GESSO_MEDIA_MAX_UPLOADS` | `4` | Concurrent uploads. Others get 503 + `Retry-After`. |
| `--media-memory-mib` | `GESSO_MEDIA_MEMORY_MIB` | `512` | Shared decode memory budget. |
| `--secret` | `GESSO_SECRET` | unset | Encrypts stored AI keys and deploy tokens. At least 16 characters. Never logged. |
| `--setup-token` | `GESSO_SETUP_TOKEN` | unset | Required to create the first owner when set. At least 16 characters. Never logged. Generated automatically unless the process binds loopback **and** `--origin` is localhost. |
| `--ai-test-base-url` | `GESSO_AI_TEST_BASE_URL` | unset | Test-only loopback provider origin. HTTP cannot set it. |
| `--allow-local-ai` | `GESSO_ALLOW_LOCAL_AI` | off | Allow custom OpenAI-compatible endpoints on loopback or LAN (Ollama, vLLM). Metadata stays blocked. HTTP cannot set it. |
| `--public-rate-limit-burst` | `GESSO_PUBLIC_RATE_LIMIT_BURST` | `60` | Public REST + GraphQL bucket, separate from the editor. |
| `--public-rate-limit-refill` | `GESSO_PUBLIC_RATE_LIMIT_REFILL` | `10` | Public tokens per second. |
| `--graphql-introspection` | `GESSO_GRAPHQL_INTROSPECTION` | off | Serves `__schema` / `__type`. Off in production. |
| `--public-site` | `GESSO_PUBLIC_SITE` | unset | Site id or domain for `/api/v1` and `/graphql`. Else `Host`, else the only site. |
| `--public-concurrency` | `GESSO_PUBLIC_CONCURRENCY` | `2` | Public requests in flight. Others wait ~500 ms, then 503. |
| *(publish)* `--base-url` | `GESSO_SITE_URL` | site `base_url`, else `https://{domain}` | Canonical URLs, sitemap, robots. |
| `--healthcheck` | — | off | Probe `/healthz` and exit. Not an env var. |
| — | `RUST_LOG` | unset | Overrides `--log-level` when set. |

`gesso publish` also takes `--out` (required), `--site` (id or domain when several sites exist), and `--pretty`.

Production hardening: [Security](@/security.md). Next: [First site](@/first-site.md) after the process is reachable at `--origin`.
