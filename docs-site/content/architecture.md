+++
title = "Architecture"
description = "Crate layout, module boundaries, and the draft data model for GessoCMS."
+++

This is the map for people building GessoCMS. It follows `docs/ARCHITECTURE.md` in the repository. That file is the source of truth for implementers; change it in a PR when reality disagrees. Plugins and Postgres are still <span class="planned">planned</span>.

## Goals that shape the design

- **One binary.** Server, editor UI, migrations and publish engine ship as one `gesso` executable.
- **Zero setup.** SQLite file by default. Postgres later, same code paths.
- **Fast for visitors.** Published sites are static HTML. The server is not in the request path for visitors unless they use the content API.
- **Safe by default.** Plugins in a WASM sandbox. Strict headers. Small attack surface.
- **Parallel work.** Modules have clear owners so several people can build at once without merge conflicts.

## Layout

```
gessocms/
  crates/
    gesso-core/     domain model and rules. No I/O.
    gesso-db/       storage. SQLite, migrations, repositories.
    gesso-render/   page tree → static HTML/CSS, sitemap, folder writer.
    gesso-server/   the 'gesso' binary. HTTP, auth, API, publishing, media.
  editor/           editor UI (Preact + TypeScript + Vite)
  e2e/              browser tests
  templates/        starter page trees (JSON)
  assets/brand/     logo files
  docs/
  docs-site/        this documentation site
  Dockerfile
```

Dependencies point one way:

```
gesso-server ──▶ gesso-db ──▶ gesso-core
      │                           ▲
      ├──────────▶ gesso-render ──┘
      └───────────────────────────┘
```

`gesso-core` never depends on the others. If a rule needs the database, it still belongs in core as pure logic, and db only loads and saves.

## Modules

### `gesso-core`

- `content`: sites, pages, the layout tree (nodes), collections, fields, collection items.
- `roles`: owner, editor, viewer and what each can do.
- `changes`: the patch format used by undo, named versions, and AI proposals. Validation sits next to the types.

### `gesso-db`

- Connection and migrations (`migrations/NNNN_name.sql`).
- One repository module per aggregate: `sites`, `pages`, `collections`, `users`, `media`, `versions`.
- Queries use sqlx macros (`query!`, `query_as!`) so SQL is checked at compile time. Checked-in `.sqlx/` offline data keeps CI from needing a database.
- Rule for parallel work: **one migration file per issue**, numbered with the issue number (for example `0107_media.sql`), so migrations never collide.

### `gesso-server`

Modules, each in its own file or folder:

- `http`: router assembly, shared middleware (CSP, CSRF, rate limits), error type.
- `auth`: passkeys (WebAuthn), sessions, lockout, role checks.
- `content`: editor REST for pages, collections, fields and items. `POST /api/editor/pages` creates a page.
- `graphql`: schema generated from collections, served at `/graphql`. Queries only.
- `media`: uploads, validation, resizing, serving.
- `templates`: starter page trees from `templates/*.json`.
- `publish`: `POST /api/editor/pages/{id}/publish` and `gesso publish --out`.
- `ai`: bring-your-own-key calls. Needs `--secret`. Returns proposed changes and does not apply them directly.
- `versions`: the page change log and named versions.
- `import`: zip of HTML and CSS onto pages, media, and collections.
- `editor_assets`: serves the embedded editor build under `/editor`.
- Later: `plugins` (wasmtime). <span class="planned">planned</span>

`/` redirects to `/editor/`. `/healthz` returns `ok`. Passkeys, the editor, publish, the public API, AI, versions, and zip import are in the binary.

### `editor/`

- `src/shell`: top bar, panels layout.
- `src/canvas`: renders the page in an iframe, selection, hover outlines.
- `src/layers`: tree of nodes.
- `src/panels/design`, `src/panels/content`, `src/panels/ai`: the three right-panel tabs.
- `src/state`: document store, command log for undo/redo.
- `src/api`: typed client for the server.

## Frontend stack: Preact + TypeScript + Vite

Why Preact:

- It is about 4 KB gzipped and has the same component model and hooks as React, so most people already know it.
- The editor is an app, not a content site, so we do not need SSR or a meta-framework.
- Vite gives fast dev and a small static build that is easy to embed in the binary with `rust-embed`.
- Plain TypeScript without a framework would mean writing our own state and rendering glue for a canvas editor. That is more code to maintain than Preact costs.

Considered: Svelte (great output size, but a compiler and its own syntax), Solid (fast, smaller community), vanilla TS (no dependencies, more glue code). If Preact ever becomes a bottleneck for canvas rendering, the canvas can render imperatively without changing the panels.

## Data model (draft)

| Entity | Columns |
| --- | --- |
| `sites` | id, name, domain, settings_json, created_at |
| `users` | id, email, display_name, role (owner / editor / viewer), created_at |
| `passkeys` | id, user_id, credential_id, public_key, sign_count, created_at |
| `sessions` | id, user_id, token_hash, expires_at |
| `pages` | id, site_id, slug, title, tree_json, seo_json, updated_at |
| `collections` | id, site_id, name, slug |
| `fields` | id, collection_id, name, key, type, required, position. Types: text, richtext, number, date, image, ref, bool |
| `items` | id, collection_id, slug, data_json, status (draft / published), updated_at |
| `media` | id, site_id, filename, mime, width, height, size, sha256, created_at |
| `versions` | id, site_id, target_kind (page / item), target_id, snapshot_json, author_id, created_at |
| `changes` | id, site_id, target_kind, target_id, patch_json, source (user / ai), status (proposed / kept / undone), created_at |
| `audit_log` | id, actor_id, action, target, meta_json, created_at |

Notes:

- A page's layout is a JSON tree of nodes. Each node has an `id`, `kind`, style props, and either literal content or a binding to a collection field.
- Collection items store field values in `data_json`, validated against `fields`.
- Every edit is a **change** (a patch). Undo applies the inverse. A version is a snapshot. AI writes a change with `source = ai` and `status = proposed`; the user keeps or undoes it.
- IDs are ULIDs stored as text.

## Requests

| Who | Path | Role |
| --- | --- | --- |
| visitor | static files (published HTML/CSS/images) | no server logic |
| visitor | `/api/v1/…`, `/graphql` | content API, read-only, public |
| editor | `/editor` | embedded UI |
| editor | `/api/editor/…` | authenticated, CSRF-protected |

The editor API is in the binary and requires a session. The public paths serve published content only. Static files are what `gesso publish` writes; the process does not serve that folder itself.

## Security baseline

In the binary: CSP with no inline scripts, CSRF tokens on editor mutations, rate limits per IP, login lockout, an egress allowlist for AI calls, upload validation by sniffed type and size with re-encoding of images, and an audit log. Import does not fetch remote URLs. Signed releases are <span class="planned">planned</span>. See [Security](@/security.md).
