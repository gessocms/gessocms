+++
title = "Put your site on the internet"
description = "One server, Docker Compose and Caddy: the editor and the website with https."
weight = 27
[extra]
group = "Every site"
+++

This is the way we recommend. You need a server with Docker and [Caddy](https://caddyserver.com/docs/install), and two names that lead to it: one for the website, such as `www.example.com`, and one for the editor, such as `cms.example.com`.

What has been tried: the way with Docker and Caddy on this page has not been carried out on a real server yet. Only its Compose file was checked for mistakes. The way with nginx was carried out on one computer on December 26, 2026, with Gesso 0.0.1, nginx 1.30.9 and a certificate made there: the editor and the published site answered on their addresses.

Would you rather keep Gesso on your computer and only send the finished pages somewhere? See [Send the site to a host](@/run/hosts.md).

1. **Get the files**
   On the server, as there is no finished image yet:

<!-- not run: clones from GitHub -->
```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
```

2. **Write your names into `deploy/docker-compose.yml`**
   `GESSO_ORIGIN` is the exact address of the editor, `https://cms.example.com`. `GESSO_RP_ID` is `example.com`.
3. **Choose the secrets**
   Save the first one in your password manager. Backups are of little use without it.

<!-- not run: starts containers; see "What has been tried" on this page -->
```sh
export GESSO_SECRET="$(openssl rand -base64 24)"
export GESSO_SETUP_TOKEN="$(openssl rand -base64 24)"
export GESSO_METRICS_TOKEN="$(openssl rand -base64 24)"
echo "$GESSO_SETUP_TOKEN"
docker compose -f deploy/docker-compose.yml up --build -d
```

4. **Give Caddy your names**
   Put this in `/etc/caddy/Caddyfile` and run `caddy reload --config /etc/caddy/Caddyfile`. Caddy gets the certificates by itself.

```caddy
cms.example.com {
	reverse_proxy 127.0.0.1:4848
}

www.example.com {
	# Visitors get the website. The editor answers only at its own name.
	@editor path /editor /editor/* /api/editor/* /api/auth/*
	respond @editor 404
	reverse_proxy 127.0.0.1:4848
}
```

5. **Open `https://cms.example.com/editor/`**
   Enter the setup token from step 3 and make your account, or choose **Move a site here from another server** to bring [the site from your computer](@/run/move.md).
6. **Enter the address of the website**
   Under **Settings**, then **Site**: `https://www.example.com`. Publish, and look at it from a phone.
7. **Make sure that you get your data back**
   Set up [backups](@/run/backup.md) before you do anything else.

## If it went wrong

- **The browser shows 421.** The address in the browser is not the one in `GESSO_ORIGIN`. Correct it and start again.
- **There is no certificate.** The name does not lead to the server yet, or ports 80 and 443 are closed.
- **You cannot sign in: the page only comes back.** The editor is opened without https.
- **The log says that a header was ignored.** `GESSO_TRUSTED_PROXY` does not contain the address of the proxy. Until it does, all visitors share one limit. See [Trusted addresses](@/run/proxy.md#trusted-proxy-headers).
- **Nothing answers.** `docker compose -f deploy/docker-compose.yml logs` shows the reason.

## What the file says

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

The image already sets `HOME`, `TMPDIR`, and `SQLITE_TMPDIR` to `/data` so SQLite temp files work with a read-only root.

## Keep the editor away from the website

The editor answers only to the name in `GESSO_ORIGIN`. With the rules above, somebody who tries `/editor/` at the address of the website gets a page that does not exist. Two more ways:

- [Send the pages to a host](@/run/hosts.md) and let nobody but you reach the server.
- [Serve the finished folder](@/run/proxy.md#serve-the-finished-folder) with Caddy or nginx.

Forms and the count of visits need Gesso itself to be reachable.
