<p align="center">
  <img src="assets/brand/wordmark.svg" alt="gesso." width="260">
</p>

<p align="center">Fast, open-source visual CMS. Design visually, ask AI to build, own your site.<br>Rust core, one binary.</p>

---

> **Status: pre-alpha.** Nothing here is usable yet. We're building the alpha in the open, and the plan is in [docs/ROADMAP.md](docs/ROADMAP.md). Star or watch the repo if you want to see it come together.

## Goal

GessoCMS aims to be the fastest and most secure CMS. Published sites are static files, the core is Rust, and plugins will run in a WASM sandbox.

## Why

Gesso is the white primer painters put on a canvas before the first stroke. That's the idea: a clean surface you can build on, and you own it.

Visual site builders are great to design in, but you rent them. Self-hosted CMSs let you own your site, but you end up editing forms instead of the page. Gesso wants both. You click the page to change it, and the result is plain HTML on your own server.

## What it'll do

- **Edit the page itself.** Click any element on the canvas. The right panel has three tabs:
  - **Design:** spacing, type, color and layout.
  - **Content:** your pages and collections as rows.
  - **AI:** one prompt box. Describe a change and the AI proposes it, then you keep it or undo it.
- **Bring your own AI key.** Nothing goes to us.
- **Publish static HTML.** Pages are rendered ahead of time and served from a folder or a CDN. It's fast for visitors, and there's very little to attack.
- **Headless too.** Every page and collection gets a REST and GraphQL API automatically.
- **One binary.** Download it, run `gesso`, open the browser. SQLite is the default, so there's no database to set up. Postgres comes later.
- **Passkey sign-in** with owner, editor and viewer roles.
- **Media** uploads with automatic resizing.
- **Import** from other site builders, starting with the most common one.

Later: WASM plugins in a sandbox, Postgres, and multi-site for franchises and agencies.

## Stack

| Part | Choice |
| --- | --- |
| Server | Rust, [axum](https://github.com/tokio-rs/axum), tokio |
| Database | SQLite via [sqlx](https://github.com/launchbadge/sqlx) with compile-checked queries. Postgres later. |
| Editor | [Preact](https://preactjs.com) + TypeScript + Vite, embedded in the binary |
| Plugins (later) | WASM via [wasmtime](https://wasmtime.dev) |
| Browser tests | [e2e](https://github.com/e2e-inc/e2e) |

## Try the skeleton

```sh
cargo run -p gesso-server
# open http://127.0.0.1:4848
```

Docs for install (binary and Docker), first site, editor, AI, publish, and API live in [`docs-site/`](docs-site/). They are pre-alpha, like the rest of the repo.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). For security problems, see [SECURITY.md](SECURITY.md) and please report them privately.

## License

[AGPL-3.0](LICENSE). You can self-host it, change it and ship it. If you run a modified version as a service, share your changes.
