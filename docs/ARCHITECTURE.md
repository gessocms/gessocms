# Architecture

This is the map for people building GessoCMS. It's a draft. Change it in a PR when reality disagrees.

## Goals that shape the design

- **One binary.** Server, editor UI, migrations and publish engine ship as one `gesso` executable.
- **Zero setup.** SQLite file by default. Postgres later, same code paths.
- **Fast for visitors.** Published sites are static HTML. The server isn't in the request path for visitors unless they use the content API.
- **Safe by default.** Plugins in a WASM sandbox. Strict headers. Small attack surface.
- **Parallel work.** Modules have clear owners so several agents can build at once without merge conflicts.

## Layout

```
gessocms/
  crates/
    gesso-core/     domain model and rules. No I/O.
    gesso-db/       storage. SQLite, migrations, repositories.
    gesso-render/   page tree → static HTML/CSS, sitemap, folder writer.
    gesso-server/   the 'gesso' binary. HTTP, auth, API, publishing, media.
  editor/           editor UI (Preact + TypeScript + Vite)
  e2e/              browser tests (e2e library)
  templates/        starter page trees (JSON), loaded by gesso-server
  assets/brand/     logo files
  docs/
```

Dependencies point one way:

```
gesso-server ──▶ gesso-db ──▶ gesso-core
      │                           ▲
      ├──────────▶ gesso-render ──┘   (after #2; render currently uses local types)
      └───────────────────────────┘
```

`gesso-core` never depends on the others. If a rule needs the database, it still belongs in core as pure logic, and db only loads and saves.

## Modules

### `gesso-core`
- `content`: sites, pages, the layout tree (nodes), collections, fields, collection items.
- `roles`: owner, editor, viewer and what each can do.
- `changes`: the patch format used by undo, named versions and AI proposals. Validation lives next to the types.

### `gesso-db`
- Connection and migrations (`migrations/NNNN_name.sql`).
- One repository module per aggregate: `sites`, `pages`, `collections`, `users`, `media`, `versions`.
- Queries use sqlx macros (`query!`, `query_as!`) so SQL is checked at compile time. Checked-in `.sqlx/` offline data keeps CI from needing a database.
- Rule for parallel work: **one migration file per issue**, numbered with the issue number (for example `0107_media.sql`), so migrations never collide.

### `gesso-render`
Turns a page node tree into static HTML and CSS. No JavaScript by default. CSS is atomic and inlined in `<style>` (critical CSS = the whole page). Images get `width`/`height`, `srcset` from variants, and `loading="lazy"` except the first image. Collection list nodes are expanded with published items at render time. Also writes an output folder plus `sitemap.xml`.

Input types are prefixed (`RenderNode`, `RenderPage`, `RenderSite`) so they do not collide with `gesso-core`. **TODO(#18):** switch to `gesso_core::content` types once that PR merges. `gesso publish` and the public API (`/api/v1`, `/graphql`) are wired in `gesso-server`.

### `gesso-server`
Planned modules, each in its own file or folder:
- `http`: router assembly, shared middleware (CSP, CSRF, rate limits), error type.
- `auth`: passkeys (WebAuthn), sessions, lockout, role checks.
- `content`: REST endpoints for pages, collections, fields and items.
- `graphql`: schema generated from collections.
- `media`: uploads, validation, resizing, serving.
- `templates`: starter page trees from `templates/*.json`.
- `publish`: render pages to static HTML, write to a folder.
- `ai`: bring-your-own-key calls, returns proposed changes, never applies them directly.
- `editor_assets`: serves the embedded editor build under `/editor`.
- Later: `plugins` (wasmtime).

### `editor/`
- `src/shell`: top bar, panels layout.
- `src/canvas`: renders the page in an iframe, selection, hover outlines.
- `src/layers`: tree of nodes.
- `src/panels/design`, `src/panels/content`, `src/panels/ai`: the three right-panel tabs.
- `src/state`: document store, command log for undo/redo.
- `src/api`: typed client for the server.

## Frontend stack: Preact + TypeScript + Vite

Why Preact:
- It's about 4 KB gzipped and has the same component model and hooks as React, so most people already know it.
- The editor is an app, not a content site, so we don't need SSR or a meta-framework.
- Vite gives fast dev and a small static build that is easy to embed in the binary with `rust-embed`.
- Plain TypeScript without a framework would mean writing our own state and rendering glue for a canvas editor. That's more code to maintain than Preact costs.

Considered: Svelte (great output size, but a compiler and its own syntax), Solid (fast, smaller community), vanilla TS (no dependencies, more glue code). If Preact ever becomes a bottleneck for canvas rendering, the canvas can render imperatively without changing the panels.

## Data model (draft)

```
sites          id, name, domain, settings_json, created_at
users          id, email, display_name, role (owner|editor|viewer), created_at
passkeys       id, user_id, credential_id, public_key, sign_count, created_at
sessions       id, user_id, token_hash, expires_at

pages          id, site_id, slug, title, tree_json, seo_json, updated_at
collections    id, site_id, name, slug
fields         id, collection_id, name, key, type (text|richtext|number|date|image|ref|bool), required, position
items          id, collection_id, slug, data_json, status (draft|published), updated_at

media          id, site_id, filename, mime, width, height, size, sha256, created_at

versions       id, site_id, target_kind (page|item), target_id, snapshot_json, author_id, created_at
changes        id, site_id, target_kind, target_id, patch_json, source (user|ai), status (proposed|kept|undone), created_at
audit_log      id, actor_id, action, target, meta_json, created_at
```

Notes:
- A page's layout is a JSON tree of nodes. Each node has an `id`, `kind`, style props, and either literal content or a binding to a collection field.
- Collection items store field values in `data_json`, validated against `fields`.
- Every edit is a **change** (a patch). Undo applies the inverse. A version is a snapshot. AI writes a change with `source = ai` and `status = proposed`; the user keeps or undoes it.
- IDs are ULIDs stored as text.

## Requests

```
visitor ──▶ static files (published HTML/CSS/images)        no server logic
visitor ──▶ /api/v1/... , /graphql                          content API (read-only, public)
editor  ──▶ /editor                                         embedded UI
editor  ──▶ /api/editor/...                                 authenticated, CSRF-protected
```

## Security baseline

In the binary today: CSP with no inline scripts (the canvas frame is allowlisted by build-time hashes), CSRF tokens on editor mutations, rate limits per IP, login lockout, an egress allowlist for AI provider calls, upload validation by sniffed type and size with re-encoding of images, and an audit log. Signed releases and WASM plugins are still planned. See [SECURITY.md](../SECURITY.md).
