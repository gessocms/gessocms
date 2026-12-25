+++
title = "Quick start"
description = "Install GessoCMS, create an owner account, and publish a first page."
+++

You need Rust (see `rust-toolchain.toml`, currently 1.100.1) and Node 24, or a tagged release binary.

## Installer (tagged releases)

```sh
curl -fsSL https://raw.githubusercontent.com/gessocms/gessocms/main/install.sh | sh
gesso
```

The script downloads the Linux or macOS binary for your CPU, checks SHA-256 against `SHA256SUMS`, and puts `gesso` in `~/.local/bin`. See [Install](@/install.md).

## From source

```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
(cd editor && npm ci && npm run build)
cargo run -p gesso-server
```

Open **http://localhost:4848**, not `127.0.0.1`.

1. Enter your name, email, and a password (at least 15 characters). The first account is the owner. Save the recovery key Gesso shows once.
2. Name the site, choose a starting point and select **Create site**. **Home** then shows [what is left to do](@/first-site.md#put-your-site-online) until the site is online.
3. Click text on the homepage to edit it. Choose **Publish**. A panel says what visitors will see and where. Choose **Publish** there too.
4. Publishing rebuilds the static HTML Gesso serves at `/`. Set the public address of the site and download a zip under **Settings**, or export a folder:

```sh
gesso publish --out dist --base-url https://example.com
```

Stop the process with Ctrl-C. Data stays in `./data`.

Optional: add a WebAuthn passkey later under **Account → Security**. Passkeys are bound to `localhost`, so keep using that hostname if you enroll one.

## Docker instead

```sh
docker pull ghcr.io/gessocms/gessocms:latest
docker run --read-only --cap-drop ALL --security-opt no-new-privileges \
  --mount type=volume,src=gesso-data,dst=/data \
  -p 127.0.0.1:4848:4848 ghcr.io/gessocms/gessocms:latest
```

Until the first tagged image exists, `docker build -t gesso .` from a clone. Then the same `localhost` URL. See [Install](@/install.md) and [Deploy](@/deploy.md).

## After the first page

- [First site](@/first-site.md) — the menu, teammates, optional passkeys.
- [Editor](@/editor.md) — canvas, publishing, history, review, comments.
- [AI](@/ai.md) — enter your own key of a provider. Gesso encrypts it with a key that it makes itself on the first start: `secret.key` in the data directory. It is not in backups, so [keep a copy](@/security.md#secrets-at-rest).
