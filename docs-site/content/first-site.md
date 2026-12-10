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

Or the [Docker image](@/install.md#docker). Open `http://127.0.0.1:4848`. You should land on `/editor/`.

The first visit asks you to create the owner account with a passkey. After that, sign in with the same device.

Stop the process with Ctrl-C. Data stays in `./data` (`gesso.db`, `uploads/`, `media/`). Docker stores the same files in the `/data` volume.

## What you get

The editor shell: canvas, layers, and the Design / Content / AI tabs. [Media](@/editor.md#media) is the button in the top bar.

The binary also ships three small starter templates (`blank`, `landing`, `blog`) in gesso's page/node JSON. `GET /api/editor/templates` lists them once you are signed in. Applying one from the UI is not wired up yet.

## Not here yet

| You might look for | Status |
| --- | --- |
| Static publish to a folder | <span class="planned">planned</span> — [Publish](@/publish.md) |
| Public REST / GraphQL | <span class="planned">planned</span> — [API](@/api.md) |
| AI that calls a provider | <span class="planned">planned</span> — [AI](@/ai.md) |
| Import from another builder | <span class="planned">planned</span> |

When those land, this page should shrink to: install, run `gesso`, sign in, edit, publish.
