+++
title = "Behind Caddy, nginx or a tunnel"
description = "What a web server in front of Gesso has to pass on, with files to copy."
weight = 56
[extra]
group = "The server"
+++

1. **Start Gesso on the inside only**
   So that nobody gets past the web server:

<!-- keeps running -->
```sh
gesso --addr 127.0.0.1:4848 \
  --origin https://cms.example.com \
  --rp-id example.com \
  --trusted-proxy 127.0.0.1
```

2. **Let the web server pass on the name**
   The editor answers only to the host name in `--origin`, so `Host` has to arrive unchanged.
3. **Let it pass on large files and slow answers**
   Uploads go up to 200 MB, and an answer of the AI can take 75 seconds.

## Caddy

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

A ready file with the website beside it is [`deploy/Caddyfile`](https://github.com/gessocms/gessocms/blob/main/deploy/Caddyfile). [Put your site on the internet](@/run/internet.md) goes through it step by step.

## nginx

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

`client_max_body_size` must exceed the largest file the media library takes (`GESSO_MEDIA_MAX_AV_BYTES`, default 200 MiB) plus multipart overhead. The AI prompt route can take up to 75 seconds; keep `proxy_read_timeout` at least that high if somebody uses an AI key.

## Cloudflare Tunnel

Run `cloudflared` on the same host as Gesso, pointing a public hostname at `http://127.0.0.1:4848`. Set `GESSO_ORIGIN` to the public `https://` hostname and `GESSO_RP_ID` to its registrable domain. Set `GESSO_TRUSTED_PROXY=127.0.0.1` so Gesso reads the last `X-Forwarded-For` hop that cloudflared sends.

The session cookie is `__Host-gesso_session`: `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`. Browsers require HTTPS (or localhost). Safari refuses such a cookie on `http://localhost` too, so there, and only there, Gesso gives it one named `gesso_session` without `Secure`. A tunnel that serves HTTP will not keep people signed in.

Give the website a name of its own. At the name of the editor every visitor reaches the page to sign in.

## Trusted proxy headers

Gesso keys rate limits and lockout by client IP. It reads `X-Forwarded-For` **only** when the TCP peer matches `--trusted-proxy` / `GESSO_TRUSTED_PROXY`. That value is a comma-separated list of IPs and CIDR ranges (for example `10.0.0.0/8,172.16.0.0/12,127.0.0.1`). It uses the **last** hop in that header (the address the proxy itself appended). If the flag is unset or does not include the proxy, every visitor shares one bucket; Gesso logs a warning, once, the first time it ignores the header.

Put one proxy hop in front of Gesso, or name the CIDR ranges those hops use:

- Proxy on the same host, connecting to `127.0.0.1:4848` → `GESSO_TRUSTED_PROXY=127.0.0.1`
- Proxy on the host or in another container, Gesso in Docker → the peer is a Docker network address: `GESSO_TRUSTED_PROXY=172.16.0.0/12`, or all private ranges as in the compose file above
- Several private hops → `GESSO_TRUSTED_PROXY=10.0.0.0/8,172.16.0.0/12,192.168.0.0/16`
- IPv6 clients are rate-limited by `/64`

Do not point this at an untrusted hop. Spoofed `X-Forwarded-For` is ignored unless the peer matches.

## AI apps

Pass `/mcp`, `/oauth/authorize`, `/oauth/token`, `/oauth/revoke` and `/.well-known/` on to Gesso together with `/editor/` and `/api/`, and set `GESSO_ORIGIN` to the public https address. Do not put a password or a login page of the proxy in front of `/mcp`: the app cannot get past it.

Your site may still have pages at `/mcp/` or below `/oauth/`. Gesso takes only the addresses above, and shows a browser that opens `/mcp` the page of that name.

## Serve the finished folder

This is the second way. The first one, with both names leading to Gesso, is on [Put your site on the internet](@/run/internet.md), and needs none of what follows.

`gesso publish --out /var/www/gesso` writes the website as files. A web server can then give them out without asking Gesso. Run it again after you publish: the folder does not follow by itself.

### With Caddy

Put this in place of the part for `www.example.com`:

```caddy
www.example.com {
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

### With nginx

`deploy/nginx.conf` has this after the part for the editor:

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

### Security headers and compression

Each site gets its own Content-Security-Policy, worked out from what its pages use: the video and map players, the web font, the analytics services, pictures from other websites and the form address. A site that uses none of them allows nothing from outside. Gesso sends the policy itself when it serves the site at `/`. Everywhere else it comes from the `_headers` file in the published folder:

- **Cloudflare Pages and Netlify** read `_headers` by themselves, from the deploy adapters and from an uploaded folder.
- **Caddy and nginx** do not. Write the headers into a file for them after a publish that adds an embed, a font or an analytics service, and reload. For Caddy:

```sh
sed -n '/^\/\*$/,/^\/media/ s/^  \([^:]*\): \(.*\)$/header \1 "\2"/p' \
  /var/www/gesso/_headers > /etc/caddy/gesso-headers.caddy
```

Then load it with `caddy reload --config /etc/caddy/Caddyfile`. For nginx:

```sh
sed -n '/^\/\*$/,/^\/media/ s/^  \([^:]*\): \(.*\)$/add_header \1 "\2" always;/p' \
  /var/www/gesso/_headers > /etc/nginx/gesso-headers.conf
```

Then load it with `nginx -s reload`.

- **S3 and R2** cannot attach these headers to a bucket. Set them on the CDN in front.

HTML, CSS, SVG, XML, JSON and scripts are compressed when you publish. The `.br` and `.gz` files next to them are for web servers that send precompressed files, as both examples do. The ZIP download and the deploy adapters leave them out, because hosts compress for themselves.

If you use Cloudflare-style `_redirects` from `gesso publish`, configure 301s on the public host separately unless that host honors `_redirects`.

## If it went wrong

- **421.** The host name does not arrive, or is not the one in `--origin`.
- **An upload stops at 1 MB.** That is the limit of nginx: set `client_max_body_size`.
- **Others in the editor are seen late.** The web server collects `/api/editor/stream` before it passes it on. Turn that off for this address.
- **The website looks unstyled, or a film does not play.** The security headers are from an older version of the site. Write them again after publishing.
