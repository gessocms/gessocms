+++
title = "Introduction"
description = "GessoCMS is a visual CMS you host yourself. Design on a canvas, publish static HTML."
+++

GessoCMS is a visual CMS you host yourself. You edit the page on a canvas, not a form. Publish writes static HTML. One Rust binary and one SQLite file.

You can run the binary, create an owner account, edit, publish, serve the static site at `/`, export a zip or folder, deploy to a host, and read the public API. Items that are not in the tree yet are marked <span class="planned">planned</span>.

## What it is for

Visual builders are pleasant to design in, but you rent them. Self-hosted CMSs let you own the files, but you often edit fields instead of the page. Gesso is meant to do both: click the page to change it, and keep plain HTML on your own machine.

## What it does

- **Visual editor.** Click a text on the page and type. Under **Build** you see the layers of the page and change how each block looks. Undo, and a history with the changes marked. The workspace holds pages, posts, a publishing calendar, forms, analytics, and team settings.
- **Email and password accounts.** Owner, editor, contributor, reviewer, and viewer roles. Sign up and sign in with email and password. Two-step sign-in that owners can require per role, optional WebAuthn passkeys, account recovery, and multi-device session management. Owners invite teammates.
- **Review before publishing.** A site can require that a second person approves every change to the live site. Reviews, scheduled releases and mentions reach people in the workspace and by email, and owners get an audit log.
- **Eleven first-party extensions.** RSS, llms.txt, JSON-LD, table of contents, reading time, home link, safer external links, a contact form hook, publish stats, and two for brands with many locations: a page for each, or a website for each. They ship in the binary.
- **Add-ons from others.** Blocks and small programs in one file. A program does only what an owner allows, without files or network. There is no store.
- **Publish static HTML.** Visitors hit files Gesso serves at `/` after you publish (and the same files from `gesso publish --out` or a zip download). Draft SEO, social cards, canonicals, redirects, and a pre-publish link check ship with the page.
- **Headless API.** REST at `/api/v1/…` and GraphQL at `/graphql`, published pages and content types only.
- **Media.** Searchable library, lossless PNG recompression, usage tracking, and draft image replacement. Uploads are sniffed and re-encoded; SVGs are sanitized.
- **Forms and analytics.** Hosted forms on the running server. Opt-in page views and Core Web Vitals. Nothing is collected until an owner enables it.
- **Bring your own AI key.** Prompts go to the provider you configure. It is encrypted on your server.
- **Connect an AI app.** Claude, ChatGPT and other MCP apps can read your site and suggest changes, with the rights of the person who connected them. Nothing changes until somebody keeps it. See [AI apps](@/ai-apps.md).
- **One binary.** Download, run `gesso`, open a browser. Everything is in one SQLite file and one folder. There is no database server to run.

Later: multi-site.

## Stack

| Part | Choice |
| --- | --- |
| Server | Rust, axum, tokio |
| Database | SQLite via sqlx |
| Editor | Preact + TypeScript + Vite, embedded in the binary |
| Extensions | Eleven first-party extensions in the binary. Blocks from a template, and WebAssembly programs in [wasmi](https://github.com/wasmi-labs/wasmi), from [others](@/addons.md). |
| Browser tests | e2e |

## These docs

- [Quick start](@/quick-start.md) — build, run, create the owner account.
- [Install](@/install.md) — installer, binary, Docker, flags.
- [Deploy](@/deploy.md) — Compose, reverse proxies, static hosts, environment variables.
- [First site](@/first-site.md) — starters, putting the site online, teammates.
- [Import](@/import.md) — move a site from WordPress, Ghost, Webflow, files or a feed.
- [Editor](@/editor.md) — canvas, layers, review, calendar, comments.
- [Content types](@/collections.md) — fields, items, lists, history.
- [Add-ons from others](@/addons.md) — install blocks and small programs that other people made, or make your own.
- [Template files](@/template-files.md) — save a page to start others from, take pages to another site, the gallery.
- [SEO, media & forms](@/seo.md) — metadata, library, hosted forms, traffic.
- [Auth & team](@/auth.md) — email and password, optional passkeys, recovery, RBAC.
- [Roles & review](@/governance.md) — permissions, approval, notifications, audit log.
- [API](@/api.md) — REST, GraphQL, editor, forms, and analytics.
- [API reference](@/api-reference.md) — every path and answer of the public REST API.
- [Management API](@/management-api.md) — keys for programs that write, revisions, repeating safely, the TypeScript client.
- [Command line](@/command-line.md) — content, content types, media and types with the `gesso` program.
- [A site with Astro](@/astro.md) — a small website of your own that reads and writes.
- [Operations](@/operations.md) — upgrades, health, backups, troubleshooting.
- [Security](@/security.md) — threat model and production checklist.

The implementer's map in the repo is `docs/ARCHITECTURE.md`. If this site and that file disagree, the file in `docs/` wins.
