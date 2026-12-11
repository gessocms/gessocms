+++
title = "First site"
description = "Run gesso, create the owner passkey, and open the editor."
+++

## Run it

From a clone of the repo:

```sh
(cd editor && npm ci && npm run build)
cargo run -p gesso-server
```

Or the [Docker image](@/install.md#docker). Open `http://localhost:4848`. You should land on `/editor/`.

Use `localhost`, not `127.0.0.1`. The default passkey origin is `http://localhost:4848` and the relying party id is `localhost`. Browsers treat those as a different site from `127.0.0.1`, so a passkey created on one will not sign you in on the other.

The first visit asks you to create the owner account with a passkey. After that, sign in with the same device.

Stop the process with Ctrl-C. Data stays in `./data` (`gesso.db`, `uploads/`, `media/`). Docker stores the same files in the `/data` volume.

## What you get

The editor shell: canvas, layers, and the Design / Content / AI tabs. [Media](@/editor.md#media) is the button in the top bar. **New** creates a page (on an empty database it also creates a default site, so you do not need an import to start). **Publish** marks the open page published. **Versions** saves and restores a named snapshot.

The binary also ships three small starter templates (`blank`, `landing`, `blog`) in gesso's page/node JSON. `GET /api/editor/templates` lists them once you are signed in. Applying one from the UI is not wired up yet.

## Also in the binary

| | |
| --- | --- |
| Static publish | [Publish](@/publish.md) — `gesso publish --out dist` |
| Public REST / GraphQL | [API](@/api.md) — published content only |
| AI that calls a provider | [AI](@/ai.md) — set `--secret` first |
| Zip import | `POST /api/editor/import` with a `file` part. HTML and CSS only. No remote fetches. |

Then: install, run `gesso`, sign in on `localhost`, edit, publish.
