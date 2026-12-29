<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark-dark.svg">
    <img src="assets/brand/wordmark.svg" alt="gesso." width="260">
  </picture>
</p>

<p align="center"><strong>Click your website. Change it.</strong><br>A free, open-source CMS. You edit the page itself, and it publishes plain files from your own server.</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="website/pictures/edit-dark.webp">
  <img src="website/pictures/edit-light.webp" alt="The Gesso editor with the page of a flower shop. The price of ten roses is selected and now says 15 euros. Above the page it says: Live. Changes not published.">
</picture>

---

[Website](https://gessocms.com) · [Docs](https://docs.gessocms.com) · [Run it now](#run-locally) · [Roadmap](docs/ROADMAP.md) · [Changelog](CHANGELOG.md)

## Status

Gesso 0.1 is an early version. Everything that is described below is in it. Before you rely on it, know what nobody has tried so far:

- Its security, by somebody from outside. We tested it ourselves, and [SECURITY.md](SECURITY.md) says how to tell us what you find.
- A real server with a domain. It ran on our own computers and on those of GitHub.
- Claude and ChatGPT themselves. AI apps were tested with programs that stand in for them.
- Moving a real website in. The importers were tested with example sites that we wrote ourselves.
- The [deploy files](deploy/README.md) for Railway, Render, Fly, Coolify and CasaOS.
- The Portuguese and Spanish texts of the editor, which no native speaker has read.

## Goal

A CMS that does much with little memory and processor time, and gives an attacker little to work with. Published sites are static files, the core is Rust, and the programs of add-ons run in a WASM sandbox. [`bench/`](bench/README.md) has scripts to compare it with other systems, and [the results](docs/benchmarks/README.md) say where others do better.

## Why

Gesso is the white primer painters put on a canvas before the first stroke. That's the idea: a clean surface you can build on, and you own it.

Visual site builders are great to design in, but you rent them. Self-hosted CMSs let you own your site, but you end up editing forms instead of the page. Gesso wants both. You click the page to change it, and the result is plain HTML on your own server.

## What it does

- **Visual editor.** Click the canvas. **Edit** for writing; **Build** for layers, Design, Pages, and AI. Named versions include a visual comparison of the saved snapshot against the draft.
- **Home and one menu.** What waits for you, your drafts and what goes live next, and the entries your role can use. Page library, activity, publishing calendar, starter templates (`local-business`, `chain`, `restaurant`, `club`, `event`, `north-studio`, `product-launch`, `blog`, `journal`, `portfolio`, `handbook`, `changelog`, `blank`), collections, appearance, forms, analytics, team, and messages.
- **Email and password accounts.** Create an owner account with your email and a password. Optional WebAuthn passkeys live under **Account → Passkeys**. Argon2id password hashes, a single-use recovery key, and multi-device session management. Owners invite teammates. Two-step sign-in with an authenticator app, which owners can require per role. First-run setup needs the token from the terminal unless your browser is on the same computer.
- **Review before publishing.** Owner, editor, contributor, reviewer, and viewer roles, and roles of your own, for the whole site or a part of it. A site can require a second person to approve every change to the live site. Notifications in the workspace and by email, signed webhooks with retries, and an audit log with CSV export.
- **First-party extensions.** RSS, llms.txt, JSON-LD Article, table of contents, reading time, home link, safer external links, a contact form hook, publish stats, and two for brands with many locations: a page for each, or a website for each. They ship in the binary.
- **Add-ons from others.** Blocks from a checked template, and small WebAssembly programs that do only what an owner allows, without files or network. One file, no store. A [guide](https://docs.gessocms.com/build/extension/) and two examples show how to make one.
- **Publish static HTML.** Publish a snapshot in the editor (with checks for links, pictures and search, an optional review, a schedule and a way back), and Gesso updates only the pages that changed. Deploy to Cloudflare Pages, Netlify or S3/R2, download a zip, or run `gesso publish --out dist`. Visitors get finished files, from Gesso itself or from a host of your choice.
- **Headless too.** Published pages and collections on `GET /api/v1/…` and `GET`/`POST /graphql`. Drafts stay out. With a key, programs also write and publish: over `/api/v1/manage`, from the command line, or with the TypeScript client in `packages/client`.
- **Moving in.** From WordPress (with pages made in Gutenberg, Elementor, Divi, WPBakery and Bricks), Ghost, Webflow, Hugo and other Markdown sites, HTML, spreadsheets and feeds. You see the plan first, and can take the whole import back. See [Import](https://docs.gessocms.com/run/import/).
- **Several languages.** Pages, posts, the menu and forms are translated beside their originals, each language with its own addresses. The editor is in English, Portuguese (Brazil) and Spanish.
- **Many locations.** One website with a [page for each shop](https://docs.gessocms.com/run/locations/), or a [website for each](https://docs.gessocms.com/run/brand-network/) that follows one head office. One change reaches all of them, or only some, and can be taken back.
- **Media.** Searchable library, sniffed uploads, re-encoded rasters with small WebP versions in every size, sanitized SVGs, lossless PNG recompression, usage tracking, and replace-in-drafts.
- **Forms and analytics.** Hosted forms on the running process. Opt-in page views and Core Web Vitals. Nothing is collected until an owner enables it.
- **Connect an AI app.** Claude, ChatGPT and other MCP apps can read your site over `/mcp` and suggest changes, with a sign-in in the browser or a key. Nothing goes live until a person has kept it.
- **Bring your own AI key.** Prompts go to the provider you configure (OpenAI, Anthropic, Google, Mistral, Groq, xAI). Save the key under **Settings → AI → AI settings**; it is encrypted on your server.
- **One binary.** Run `gesso`, open a browser. Everything is in one SQLite file and one folder. There is no database server to run.

## Stack

| Part | Choice |
| --- | --- |
| Server | Rust, [axum](https://github.com/tokio-rs/axum), tokio |
| Database | SQLite via [sqlx](https://github.com/launchbadge/sqlx) with compile-checked queries |
| Editor | [Preact](https://preactjs.com) + TypeScript + Vite, embedded in the binary |
| Extensions | First-party extensions in the binary (RSS, llms.txt, JSON-LD, TOC, reading time, home link, and others). Add-ons from others run in [wasmi](https://github.com/wasmi-labs/wasmi). |
| Browser tests | [e2e](https://github.com/e2e-inc/e2e) |

## Install

On Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/gessocms/gessocms/main/install.sh | sh
```

The script picks the Linux or macOS binary for your machine, checks its SHA-256 against `SHA256SUMS`, and installs `gesso` to `~/.local/bin` (or `$GESSO_INSTALL_DIR`). Start it with `~/.local/bin/gesso` and open `http://localhost:4848`. For Windows, `gesso-x86_64-pc-windows-msvc.exe` is on the page of the [release](https://github.com/gessocms/gessocms/releases/latest).

The Docker image, for x86_64 and arm64:

```sh
docker pull ghcr.io/gessocms/gessocms:latest
```

How to run it safely, and how to check a download, is in the [docs](https://docs.gessocms.com/run/install/).

## Run locally

To build Gesso from its source, use Node 24 and the Rust toolchain pinned in this repository. Build the editor first so the server embeds it. The last step takes minutes and more than 8 GB of memory. With less, see [What building needs](https://docs.gessocms.com/run/install/#what-building-needs).

```sh
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso
./target/release/gesso
# open http://localhost:4848
```

Open [Gesso](http://localhost:4848), enter your name and email, choose a password, and create the owner account. Name your site, pick a starter such as `local-business`, `blog`, `portfolio` or `blank`, and choose **Create site**. Click text to edit your homepage, use **+ Add** for new content, or choose **Build** for layout and styling. Choose **Publish** when ready — Gesso rebuilds the static HTML it serves at `/`. Select the Gesso wordmark to browse pages, preview drafts, and review recent activity. Owners can invite teammates from **Settings → People**, download a zip of the site, and configure deploys under **Settings**. On later visits, sign in with email and password. Add a passkey later under **Account → Passkeys**.

Save the single-use recovery key somewhere safe when you set a password. If every owner is locked out, run `gesso reset-owner` on the server. See the [account recovery guide](https://docs.gessocms.com/run/lost-access/).

Passkeys, if you enroll one, are bound to `localhost`, not `127.0.0.1`. Saved passwords and API keys are encrypted with `GESSO_SECRET` (`--secret`, at least 16 characters), or with a key generated at `data/secret.key`. Backups leave that file out, so keep a copy. You can still export with `gesso publish --out dist`.

## Docs

| | |
| --- | --- |
| Product docs | [docs.gessocms.com](https://docs.gessocms.com) (source: [`docs-site/`](docs-site/)) |
| Install | [Install Gesso](https://docs.gessocms.com/run/install/) |
| API | [Read content through the API](https://docs.gessocms.com/build/content-api/) |
| Architecture | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Security | [SECURITY.md](SECURITY.md) |

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). For security problems, see [SECURITY.md](SECURITY.md) and please report them privately.

## License

[AGPL-3.0](LICENSE). You can self-host it, change it and ship it. If you run a modified version as a service, share your changes.
