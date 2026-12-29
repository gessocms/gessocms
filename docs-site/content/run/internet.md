+++
title = "Put your site on the internet"
description = "Send the finished pages to a host, or run Gesso on a server of your own."
weight = 27
[extra]
group = "Every site"
+++

There are two ways:

- **Without a server.** Gesso stays on your computer, and a host such as Netlify or Cloudflare gets the finished pages. Forms, counted visits and preview links do not work for others then. See [Send the site to a host](@/run/hosts.md).
- **On a server.** Gesso runs day and night, everything works, and you can write from any computer. You need some practice with servers. The rest of this page is about this way.

## On a server

You need a server with Docker and [Caddy](https://caddyserver.com/docs/install), and two names that lead to it: one for the website, such as `www.example.com`, and one for the editor, such as `cms.example.com`.

For the sites of several clients, do this once and then see [The sites of several clients](@/run/agency.md).

1. **Get the files**
   On the server. They are for Docker Compose and Caddy:

<!-- not run: clones from GitHub -->
```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
```

2. **Write down the address and the secrets**
   With the name of your editor:

<!-- not run: writes into the source; crates/gesso/tests/deploy.rs runs a copy -->
```sh
deploy/make-env.sh cms.example.com
```

   This writes `deploy/.env`, which only you can read, and shows two things. Save `GESSO_SECRET` in your password manager: without it, a backup does not give back the saved passwords and keys. Keep the setup token for step 5. The script never replaces the file, and git leaves it out.

3. **Get the image and start it**
   The second command gives it the name that the file for Compose uses.

<!-- not run: downloads the image and starts containers; see "What has been tried" at the end of this page -->
```sh
docker pull ghcr.io/gessocms/gessocms:latest
docker tag ghcr.io/gessocms/gessocms:latest gesso:latest
docker compose -f deploy/docker-compose.yml up -d
```

   To build it from the source instead, use `docker compose -f deploy/docker-compose.yml up --build -d`. Building needs more than 8 GB of memory. With 8 GB, write `LEAN_BUILD=1` into `deploy/.env` first: that took 6 minutes on an Apple M5.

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
   Enter the setup token from step 2 and make your account, or choose **Move a site here or restore a backup** to bring [the site from your computer](@/run/move.md).
6. **Enter the address of the website**
   Under **Settings**, then **Site**: `https://www.example.com`. Publish, and look at it from a phone.
7. **Make sure that you get your data back**
   Gesso makes [backups](@/run/backup.md) by itself, on the same disk. Get one of them now, and see there how a copy reaches another computer every night.

## A small server

Gesso runs on a small server, and the steps above are all it needs. Only building it from the source does not work there. A server with 4 GB of memory or less stops in the middle, also with `LEAN_BUILD=1`. [What building needs](@/run/install.md#what-building-needs) has the numbers.

For an image of your own, build it on your computer, in a copy of the source, and send it over:

<!-- not run: builds the image and needs a server; the parts were tried on one computer -->
```sh
docker build -t gesso --build-arg LEAN_BUILD=1 .
docker save gesso | gzip | ssh you@cms.example.com docker load
```

Then do steps 1 and 2 on the server, and in step 3 only start it:

<!-- not run: starts containers -->
```sh
docker compose -f deploy/docker-compose.yml up -d
```

Both computers need the same kind of processor: `uname -m` has to say the same, where `arm64` and `aarch64` are one. For another kind, add `--platform linux/amd64` or `--platform linux/arm64` to `docker build`. That takes much longer and has not been tried.

## If it went wrong

- **The browser shows 421.** The address in the browser is not the one in `GESSO_ORIGIN`. Correct it in `deploy/.env` and start again.
- **Compose says that `GESSO_SECRET` is missing.** `deploy/.env` is not there. If this site has run before, write the value into it that you saved. With a new one, Gesso cannot read the passwords and keys that are stored.
- **The build ends with `signal: 9` or `Killed`.** There was not enough memory: see [A small server](#a-small-server).
- **There is no certificate.** The name does not lead to the server yet, or ports 80 and 443 are closed.
- **You cannot sign in: the page only comes back.** The editor is opened without https.
- **The log says that a header was ignored.** `GESSO_TRUSTED_PROXY` does not contain the address of the proxy. Until it does, all visitors share one limit. See [Behind Caddy, nginx or a tunnel](@/run/proxy.md#trusted-proxy-headers).
- **Nothing answers.** `docker compose -f deploy/docker-compose.yml logs` shows the reason.

## What the file says

This is `deploy/docker-compose.yml`. What you choose yourself is in `deploy/.env` and not here, so that `git pull` finds the file as it was.

```yaml
services:
  gesso:
    build:
      context: ..
      dockerfile: Dockerfile
      args:
        # 1 in deploy/.env builds with less memory, see lean.toml.
        LEAN_BUILD: "${LEAN_BUILD:-}"
    image: gesso:latest
    read_only: true
    cap_drop: [ALL]
    security_opt: [no-new-privileges:true]
    user: "65532:65532"
    ports:
      # GESSO_PORT is for a server with several sites, see new-site.sh.
      - "127.0.0.1:${GESSO_PORT:-4848}:4848"
    environment:
      GESSO_ADDR: "0.0.0.0:4848"
      GESSO_DATA_DIR: /data
      # The exact address of the editor, and its name for passkeys.
      GESSO_ORIGIN: "${GESSO_ORIGIN:?is missing. It is in deploy/.env: put your file back, or for a new site run deploy/make-env.sh}"
      GESSO_RP_ID: "${GESSO_RP_ID:?is missing. It is in deploy/.env: put your file back, or for a new site run deploy/make-env.sh}"
      # Who may say where a request comes from: the web server in front reaches the
      # container through the network of Docker, so it has a private address.
      GESSO_TRUSTED_PROXY: "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,127.0.0.1"
      # Encrypts stored keys and two-step sign-in. Keep a copy: without it they
      # cannot be read again.
      GESSO_SECRET: "${GESSO_SECRET:?is missing in deploy/.env. Has this site run before? Then use the value you saved, a new one cannot read what is there. For a new site run deploy/make-env.sh}"
      # Optional. Left empty, Gesso prints a setup token in its log on first start.
      GESSO_SETUP_TOKEN: "${GESSO_SETUP_TOKEN:-}"
      GESSO_METRICS_TOKEN: "${GESSO_METRICS_TOKEN:-}"
      # Optional: after how many hours without a new backup a monitor hears of it.
      # Only the name here, so it is not there at all when deploy/.env has no line.
      GESSO_BACKUP_MAX_AGE_HOURS:
      # Optional: mail for every site here. See the guide, "Mail of the server".
      # GESSO_MAIL_FROM: cms@example.com
      # GESSO_SMTP_HOST: mail.example.com
      # GESSO_SMTP_USERNAME: cms@example.com
      # GESSO_SMTP_PASSWORD: "${GESSO_SMTP_PASSWORD}"
    volumes:
      - gesso-data:/data
    restart: unless-stopped
    healthcheck:
      test: ["CMD", "/gesso", "--healthcheck"]
      interval: 30s
      timeout: 5s
      retries: 3

volumes:
  gesso-data:
```

`GESSO_SECRET` (at least 16 characters) encrypts the passwords, API keys and two-step sign-in secrets saved in the database. `GESSO_METRICS_TOKEN` is for a [monitor](@/run/monitor.md) that reads `GET /metrics` from another computer.

The image already sets `HOME`, `TMPDIR`, and `SQLITE_TMPDIR` to `/data` so SQLite temp files work with a read-only root.

## Keep the editor away from the website

Both names lead to Gesso here. That is on purpose: visitors get the finished files, and forms, page views and changes work without another step. The editor answers only to the name in `GESSO_ORIGIN`, and with the rules above somebody who tries `/editor/` at the address of the website gets a page that does not exist.

Do you want no program between your visitors and the files? Then there are two more ways:

- [Send the site to a host](@/run/hosts.md) and let nobody but you reach the server.
- [Serve the finished folder](@/run/proxy.md#serve-the-finished-folder) with Caddy or nginx, on the same server.

Forms and the count of visits need Gesso itself to be reachable.

## What has been tried

Of the files in `deploy/`: on December 26, 2026, on one computer, `deploy/make-env.sh` was tried, the image was built with `LEAN_BUILD=1`, and `docker-compose.yml` started it. `nginx.conf` was tried there too, with Gesso 0.0.1, nginx 1.30.9 and a certificate made there: the editor and the published site answered on their addresses. The `Caddyfile` has not been tried, and nothing here has been carried out on a real server yet.
