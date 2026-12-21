+++
title = "Quick start"
description = "Build GessoCMS, create an account, and publish a first page."
+++

You need Rust (see `rust-toolchain.toml`, currently 1.100.1) and Node 24. There is no tagged release; this builds `main`.

```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
(cd editor && npm ci && npm run build)
cargo run -p gesso-server
```

Open **http://localhost:4848**, not `127.0.0.1`. Passkeys are bound to `localhost`.

1. Enter your name, choose a password of at least 15 characters, and choose **Create account**. Save the recovery key. The first account is the owner. Passkeys are optional under **Account**.
2. On the dashboard, name the site, pick **Landing page**, **Blog**, or **Blank page**, and choose **Create site**.
3. Click text on the homepage to edit it. Choose **Publish**, review the checklist, and confirm.
4. Publishing rebuilds the static HTML Gesso serves at `/`. Download a zip from **Site settings**, or export a folder:

```sh
gesso publish --out dist --base-url https://example.com
```

Stop the process with Ctrl-C. Data stays in `./data`.

## Docker instead

```sh
docker build -t gesso .
docker run --read-only --cap-drop ALL --security-opt no-new-privileges \
  --mount type=volume,src=gesso-data,dst=/data \
  -p 127.0.0.1:4848:4848 gesso
```

Then the same `localhost` URL. See [Install](@/install.md) and [Deploy](@/deploy.md).

## After the first page

- [First site](@/first-site.md) — dashboard, teammates, optional password login.
- [Editor](@/editor.md) — canvas, SEO checklist, review, comments.
- [AI](@/ai.md) — start the server with `--secret` (at least 16 characters) to store a provider key.
