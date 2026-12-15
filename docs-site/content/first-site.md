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

## Create your owner account

1. Open the editor before sharing the server with anyone. The first person to finish setup becomes the owner.
2. Enter your display name and choose **Create passkey**. Follow the browser prompt and remember where you save the passkey.
3. On the dashboard, enter your site name. Gesso uses it as your homepage heading.
4. Choose **Landing page**, **Blog**, or **Blank page** and select **Create site**. Blog includes a Posts collection.
5. Edit your draft and choose **Publish** when ready. Select the Gesso wordmark to return to the dashboard, search your pages, or create another page.

Use **Sign out** in the toolbar to end your session. To return, choose **Sign in with passkey** and use the device or password manager that holds your passkey.

## Invite a teammate

As the owner, open **Account**. Choose **Viewer** for read-only access or **Editor** to allow editing and publishing. Select **Create invite link**, then **Copy link**. Share it privately. Each link works once and expires after 72 hours.

Open the link in a signed-out browser profile, enter a name and create a separate passkey. A localhost link only works on the computer running Gesso. To invite someone on another computer, host the editor at a shared HTTPS address and configure its origin and relying party ID.

## Stop the server

Stop the process with Ctrl-C. Data stays in `./data` (`gesso.db`, `uploads/`, `media/`). Docker stores the same files in the `/data` volume.

## What you get

The editor shell: canvas, layers, and the Design / Content / AI tabs. [Media](@/editor.md#media) is the button in the top bar. **New** creates a page (on an empty database it also creates a default site, so you do not need an import to start). **Publish** marks the open page published. **Versions** saves and restores a named snapshot.

The binary also ships three small starter templates (`blank`, `landing`, `blog`) in gesso's page/node JSON. `GET /api/editor/templates` lists them once you are signed in. The dashboard offers these starters before the first site is created.

## Also in the binary

| | |
| --- | --- |
| Static publish | [Publish](@/publish.md) — `gesso publish --out dist` |
| Public REST / GraphQL | [API](@/api.md) — published content only |
| AI that calls a provider | [AI](@/ai.md) — set `--secret` first |
| Zip import | `POST /api/editor/import` with a `file` part. HTML and CSS only. No remote fetches. |

Then: install, run `gesso`, sign in on `localhost`, edit, publish.
