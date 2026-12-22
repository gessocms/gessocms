+++
title = "Integrations"
description = "Nine first-party extensions, zip import, the public content API tester, and AI."
+++

Gesso talks to the outside world in four places: a static export, a public content API, optional AI providers you bring a key for, and hosted forms. There is no WASM plugin host yet. Native `.so` plugins will not be added.

## First-party extensions

**Marketplace → Extensions** installs exporters compiled into the binary. They are not a sandbox and they do not run in the visitor's browser as a CMS plugin system. Config is stored per site and applied on the next `gesso publish`.

| Id | Label | Effect |
| --- | --- | --- |
| `reading-time` | Reading time | Estimated minutes after the first heading. |
| `home-link` | Home link | A Home link at the top of every published page. |
| `table-of-contents` | Table of contents | Heading outline with in-page links. No JavaScript. |
| `external-links-noopener` | External links | `rel="noopener noreferrer"` on off-site http(s) links. Optional new tab. |
| `rss-feed` | RSS feed | Writes `/feed.xml` and links it from each document head. |
| `llms-txt` | llms.txt | Publishes `/llms.txt` with pages and optional summaries. |
| `json-ld-article` | JSON-LD Article | schema.org Article in the page head (not executable script). |
| `contact-form` | Contact form | Static HTML form that posts to your HTTPS endpoint. No JavaScript. |
| `publish-stats` | Publish stats | Writes `/analytics.json` with per-page word and heading counts. |

Owners and editors install, enable, disable, and configure them (`GET /api/editor/sites/{id}/extensions` and the install / enable / config routes). Viewers can read the catalog.

The appearance document still holds global **header/footer** components, **navigation** links, and a **theme**. Those also take effect on the next export. See [First site](@/first-site.md#reuse-content-and-style-your-site).

WASM plugins via wasmtime remain <span class="planned">planned</span>. There is no store and no third-party download.

## API testing

**Marketplace → Integrations** calls the public content API on the current host with `credentials: 'omit'`:

- `GET /api/v1/pages`
- `GET /api/v1/collections`
- `GET /graphql?query={__typename}`

The first 4000 characters of JSON (or an error string) appear in the page. These routes are unauthenticated and never see editor cookies. Full shapes are in the [API reference](@/api.md).

## Zip import

Owners and editors can `POST /api/editor/import` as `multipart/form-data` with a `file` part (a zip, max 20 MiB) and optional `site_id`. HTML and CSS inside the archive become pages, media, and collections. **Remote URLs are not fetched** (fail closed against SSRF). Local images go through the same media pipeline as uploads. At most one import runs at a time.

A paragraph or heading with links, bold text or other inline markup becomes one rich text block, so the words keep their order. Images and buttons inside a paragraph become blocks of their own at the same place. Markup outside the rich text allowlist is removed and its text stays.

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
