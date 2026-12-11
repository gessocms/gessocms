+++
title = "Introduction"
description = "GessoCMS is a visual CMS you host yourself. Pre-alpha."
+++

GessoCMS is a visual CMS you host yourself. You edit the page on a canvas, not a form. Publish writes static HTML. One Rust binary, SQLite by default.

**Status: pre-alpha.** You can run the binary, sign in with a passkey, edit, publish a page, write a static folder, and read the public API. There is no tagged release yet. Items that are not in the tree yet are marked <span class="planned">planned</span>.

## What it is for

Visual builders are pleasant to design in, but you rent them. Self-hosted CMSs let you own the files, but you often edit fields instead of the page. Gesso is meant to do both: click the page to change it, and keep plain HTML on your own machine.

## What it does

- **Edit the page itself.** Click an element. The right panel has Design, Content, and AI tabs. Undo, redo, and named versions are in the top bar.
- **Bring your own AI key.** Prompts go to the provider you configure. Nothing is sent to a Gesso service. The server needs `--secret` (at least 16 characters).
- **Publish static HTML.** Visitors hit files from `gesso publish --out`, not the app server.
- **Headless API.** REST at `/api/v1/…` and GraphQL at `/graphql`, published pages and collections only.
- **One binary.** Download, run `gesso`, open a browser. SQLite is the default. Postgres comes later.
- **Passkey sign-in** with owner, editor, and viewer roles. Use `http://localhost:4848`. A passkey registered for `localhost` will not work on `127.0.0.1`.
- **Media** uploads with resizing.
- **Import** a zip of HTML and CSS. The importer does not fetch remote URLs.
- **New page** from the editor, including the first page on an empty database.

Later: WASM plugins in a sandbox, Postgres, and multi-site.

## Stack

| Part | Choice |
| --- | --- |
| Server | Rust, axum, tokio |
| Database | SQLite via sqlx. Postgres later. |
| Editor | Preact + TypeScript + Vite, embedded in the binary |
| Plugins <span class="planned">planned</span> | WASM via wasmtime |
| Browser tests | e2e |

## These docs

- [Install](@/install.md) — binary and Docker.
- [First site](@/first-site.md) — run it and sign in.
- [Editor](@/editor.md) — Design, Content, media, new pages, publish.
- [AI](@/ai.md) — prompt box, keep or undo.
- [Publish](@/publish.md) — `gesso publish --out`.
- [API](@/api.md) — REST and GraphQL for published content.
- [Architecture](@/architecture.md) — crate layout and data model.
- [Security](@/security.md) — what is true today, how to report.
- [Contributing](@/contributing.md) — setup and PR habits.

The implementer's map in the repo is `docs/ARCHITECTURE.md`. If this site and that file disagree, the file in `docs/` wins.
