+++
title = "Introduction"
description = "GessoCMS is a visual CMS you host yourself. Pre-alpha."
+++

GessoCMS is a visual CMS you host yourself. You edit the page on a canvas, not a form. Publish will write static HTML. One Rust binary, SQLite by default.

**Status: pre-alpha.** You can run the binary, sign in with a passkey, use the editor, and upload media. Publish, the public content API, AI, and import are not shipped. Items that are not in the tree yet are marked <span class="planned">planned</span>.

## What it is for

Visual builders are pleasant to design in, but you rent them. Self-hosted CMSs let you own the files, but you often edit fields instead of the page. Gesso is meant to do both: click the page to change it, and keep plain HTML on your own machine.

## What it will do

- **Edit the page itself.** Click an element. The right panel has Design, Content, and AI tabs.
- **Bring your own AI key.** <span class="planned">planned</span> Prompts go to the provider you configure. Nothing is sent to a Gesso service.
- **Publish static HTML.** <span class="planned">planned</span> Visitors hit files, not the app server.
- **Headless API.** <span class="planned">planned</span> REST and GraphQL for pages and collections.
- **One binary.** Download, run `gesso`, open a browser. SQLite is the default. Postgres comes later.
- **Passkey sign-in** with owner, editor, and viewer roles.
- **Media** uploads with resizing.
- **Import** from other visual site builders. <span class="planned">planned</span>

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
- [Editor](@/editor.md) — Design, Content, media.
- [AI](@/ai.md) — coming soon.
- [Publish](@/publish.md) — coming soon.
- [API](@/api.md) — coming soon until #12 lands.
- [Architecture](@/architecture.md) — crate layout and data model.
- [Security](@/security.md) — what is true today, how to report.
- [Contributing](@/contributing.md) — setup and PR habits.

The implementer's map in the repo is `docs/ARCHITECTURE.md`. If this site and that file disagree, the file in `docs/` wins.
