+++
title = "Quick start"
description = "Run the GessoCMS skeleton and see what is actually there."
+++

This is the skeleton, not a working CMS. You should see a page that says it runs, and a health check. You should not expect an editor login or a published site.

## Run the binary

From the repo root:

```sh
cargo run -p gesso-server
```

Open `http://127.0.0.1:4848`. You get a placeholder page. `http://127.0.0.1:4848/healthz` returns `ok`.

Stop it with Ctrl-C. A `gesso.db` SQLite file appears in the working directory (gitignored). Migrations run on start.

To keep the database somewhere else:

```sh
cargo run -p gesso-server -- --database-url sqlite://./tmp-gesso.db
```

## Run the editor UI (separate process)

The UI is not embedded yet. <span class="planned">planned</span>

```sh
cd editor
npm ci
npm run dev
```

Open `http://localhost:5173`. You get the editor shell (top bar, layers, canvas, Design / Content / AI tabs) talking to a mock client. It does not persist to SQLite yet.

## Run Docker

```sh
docker build -t gesso .
docker run --read-only \
  --cap-drop ALL \
  --security-opt no-new-privileges \
  --mount type=volume,src=gesso-data,dst=/data \
  -p 127.0.0.1:4848:4848 \
  gesso
```

Same placeholder and `/healthz`. The database file is `/data/gesso.db` in the volume. Remove the container and start another with the same volume: the file is still there.

## What is not here yet

| You might look for | Status |
| --- | --- |
| Passkey login, roles | <span class="planned">planned</span> |
| Pages, collections, media | <span class="planned">planned</span> |
| Canvas wired to the server | <span class="planned">planned</span> |
| AI tab with a real provider | <span class="planned">planned</span> |
| Static publish | <span class="planned">planned</span> |
| REST / GraphQL | <span class="planned">planned</span> |
| Import from another builder | <span class="planned">planned</span> |
| Signed releases | <span class="planned">planned</span> |

When those land, this page should shrink to: install, run `gesso`, sign in, create a page, publish.
