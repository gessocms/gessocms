+++
title = "Integrations"
description = "Bundled export plugins, zip import, the public content API tester, and AI."
+++

Gesso talks to the outside world in four places: a static export, a public content API, optional AI providers you bring a key for, and hosted forms. There is no WASM plugin host yet. Native `.so` plugins will not be added.

## Bundled export plugins

**Marketplace → Plugins** toggles two in-process exporters. They are stored on the site appearance document and applied on the next `gesso publish`. They are not a sandbox and they do not run in the visitor's browser as a CMS plugin system.

| Id | Label | Effect |
| --- | --- | --- |
| `reading-time` | Reading time | Estimated reading time above each page, 200 words per minute. |
| `home-link` | Back to home | A home link below each inner page. Requires a published homepage. |

Owners and editors can enable or disable them (`PUT /api/editor/sites/{id}/appearance` with the existing document plus a `plugins` array of those ids, max two). Viewers can read the document.

The same appearance document holds global **header/footer** components, **navigation** links, and a **theme** (system / serif / mono font, ink and paper `#RRGGBB`, spacing). Those also take effect on the next export. See [First site](@/first-site.md#reuse-content-and-style-your-site).

WASM plugins via wasmtime remain <span class="planned">planned</span>.

## API testing

**Marketplace → Integrations** calls the public content API on the current host with `credentials: 'omit'`:

- `GET /api/v1/pages`
- `GET /api/v1/collections`
- `GET /graphql?query={__typename}`

The first 4000 characters of JSON (or an error string) appear in the page. These routes are unauthenticated and never see editor cookies. Full shapes are in the [API reference](@/api.md).

## Zip import

Owners and editors can `POST /api/editor/import` as `multipart/form-data` with a `file` part (a zip, max 20 MiB) and optional `site_id`. HTML and CSS inside the archive become pages, media, and collections. **Remote URLs are not fetched** (fail closed against SSRF). Local images go through the same media pipeline as uploads. At most one import runs at a time.

The JSON report lists created `pages`, `collections`, `media`, and `warnings` (`element`, `css`, `asset`, `remote`, `collection`, `link`). Duplicate slugs return 409.

## AI

The AI tab is a bring-your-own-key prompt box. See [AI](@/ai.md). Start the server with `--secret` / `GESSO_SECRET` (at least 16 characters). Keys are encrypted at rest (ChaCha20-Poly1305, HKDF-SHA256 of the secret). Outbound calls go only to the official host for `openai`, `anthropic`, `google`, `mistral`, `groq`, or `xai`, after DNS is checked against an allowlist. Proposals are never applied until you keep them.

## Headless consumers

Published pages and collections are available without a session:

```sh
curl -sS http://localhost:4848/api/v1/pages
curl -sS -H 'Content-Type: application/json' \
  -d '{"query":"{ pages { items { slug title } } }"}' \
  http://localhost:4848/graphql
```

Site selection, pagination, and filters: [API](@/api.md).
