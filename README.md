<p align="center">
  <img src="assets/brand/wordmark.svg" alt="gesso." width="260">
</p>

<p align="center">Fast, open-source visual CMS. Design visually, ask AI to build, own your site.<br>Rust core, one binary.</p>

---

> **Status: pre-alpha.** You can run the binary, sign in with a passkey, edit pages, publish static HTML, and read the public API. There is no tagged release yet. Product docs: [docs.gessocms.com](https://docs.gessocms.com). The plan is in [docs/ROADMAP.md](docs/ROADMAP.md).

## Goal

GessoCMS aims to be the fastest and most secure CMS. Published sites are static files, the core is Rust, and plugins will run in a WASM sandbox.

## Why

Gesso is the white primer painters put on a canvas before the first stroke. That's the idea: a clean surface you can build on, and you own it.

Visual site builders are great to design in, but you rent them. Self-hosted CMSs let you own your site, but you end up editing forms instead of the page. Gesso wants both. You click the page to change it, and the result is plain HTML on your own server.

## What it does

- **Visual editor.** Click the canvas. **Edit** for writing; **Build** for layers, Design, Content, and AI. Named versions include a visual comparison of the saved snapshot against the draft.
- **Dashboard.** Page library, activity, publishing calendar, starter templates (`north-studio`, `product-launch`, `journal`, `portfolio`, `changelog`, `blank`), collections, appearance, forms, analytics, team, and a unified inbox.
- **Passkeys first.** Owner, editor, and viewer roles. Optional Argon2id password, a single-use recovery key, and multi-device session management. Owners invite teammates. First-run setup is open only on a loopback bind with a localhost origin; any other bind or origin (including `127.0.0.1` behind a reverse proxy), or `GESSO_SETUP_TOKEN`, requires a setup token.
- **Publish static HTML.** Publish a snapshot in the editor (checklist, SEO, link check, optional review and schedule), then `gesso publish --out dist` writes the folder. Visitors hit files, not the app server.
- **Headless too.** Published pages and collections on `GET /api/v1/…` and `GET`/`POST /graphql`. Drafts stay out.
- **Media.** Searchable library, sniffed uploads, re-encoded rasters with WebP variants, sanitized SVGs, lossless PNG recompression, usage tracking, and replace-in-drafts.
- **Forms and analytics.** Hosted forms on the running process. Opt-in page views and Core Web Vitals. Nothing is collected until an owner enables it.
- **Bring your own AI key.** Prompts go to the provider you configure. Start the server with `--secret` (or `GESSO_SECRET`, at least 16 characters) and save the key in the AI tab.
- **One binary.** Run `gesso`, open a browser. SQLite by default. Postgres comes later.

Later: WASM plugins in a sandbox, Postgres, and multi-site for franchises and agencies.

## Stack

| Part | Choice |
| --- | --- |
| Server | Rust, [axum](https://github.com/tokio-rs/axum), tokio |
| Database | SQLite via [sqlx](https://github.com/launchbadge/sqlx) with compile-checked queries. Postgres later. |
| Editor | [Preact](https://preactjs.com) + TypeScript + Vite, embedded in the binary |
| Plugins (later) | WASM via [wasmtime](https://wasmtime.dev). Two bundled export plugins (`reading-time`, `home-link`) ship in the binary today. |
| Browser tests | [e2e](https://github.com/e2e-inc/e2e) |

## Run locally

Use Node 24 and the Rust toolchain pinned in this repository. Build the editor first so the server embeds it.

```sh
(cd editor && npm ci && npm run build)
cargo run -p gesso-server
# open http://localhost:4848
```

Open [Gesso](http://localhost:4848), enter your name, and choose **Create passkey**. The first account owns the site. Name your site on the dashboard, pick a starter, and choose **Create site**. Click text to edit your homepage, use **+ Add** for new content, or choose **Build** for layout and styling. Choose **Publish** when ready. Select the Gesso wordmark to browse pages, preview drafts, and review recent activity. Owners can invite teammates from **Team**. On later visits, choose **Sign in with passkey**.

For optional password access, open **Account → Password and recovery**. Confirm with your passkey and save the single-use recovery key somewhere safe. Your account name is the name you chose at registration. See the [account recovery guide](docs-site/content/first-site.md#password-access-and-recovery).

Passkeys are bound to `localhost`, not `127.0.0.1`. For the AI tab, pass `--secret` with at least 16 characters (or set `GESSO_SECRET`). Publish the static site with `gesso publish --out dist`.

## Docs

| | |
| --- | --- |
| Product docs | [docs.gessocms.com](https://docs.gessocms.com) (source: [`docs-site/`](docs-site/)) |
| Quick start | [docs-site/content/quick-start.md](docs-site/content/quick-start.md) |
| API | [docs-site/content/api.md](docs-site/content/api.md) |
| Architecture | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Security | [SECURITY.md](SECURITY.md) |

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). For security problems, see [SECURITY.md](SECURITY.md) and please report them privately.

## License

[AGPL-3.0](LICENSE). You can self-host it, change it and ship it. If you run a modified version as a service, share your changes.
