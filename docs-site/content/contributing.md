+++
title = "Contributing"
description = "How to build, test, and send a change to GessoCMS."
+++

Thanks for wanting to help. Keep changes small and tested.

## Setup

You need Rust (see `rust-toolchain.toml`) and Node 24.

```sh
cargo build
cargo test

cd editor
npm ci
npm run dev
```

To build these docs (needs [Zola](https://www.getzola.org/) 0.23.6). CI's `docs` job runs `zola build` and fails on broken internal links:

```sh
cd docs-site
zola serve   # preview
zola build   # writes gitignored public/
```

## Working on a change

1. Pick an issue or open one. Say you're on it so nobody duplicates the work.
2. Branch from `main` and open a pull request.
3. Keep PRs small and focused on one thing.
4. Add tests. Rust unit tests go next to the code. Browser tests use [e2e](https://github.com/e2e-inc/e2e), see `e2e/`.
5. Before pushing, run:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Editor changes also need `npm run lint`, `npm test` and `npm run build` in `editor/`. New texts of the editor go into its catalogue: run `node scripts/words.mjs` there. Docs-only changes need `zola build` in `docs-site/`.

## Where things live

- `crates/gesso-core`: domain model, no I/O
- `crates/gesso-db`: SQLite, migrations
- `crates/gesso-server`: the `gesso` binary, HTTP, API, publishing
- `editor/`: the editor UI
- `docs/ARCHITECTURE.md`: module boundaries and the data model
- `docs-site/`: this documentation site
- `Dockerfile`: the release-shaped container image

Issues are split so each owns its own files. Shared files (router assembly, migrations list) get small, additive edits. Do not reach into another issue's tree unless the change cannot live anywhere else.

## Security reports

Vulnerabilities go through private GitHub advisories, not public issues. See [Security](@/security.md).

## License

By contributing you agree your work is licensed under AGPL-3.0-only. The repository has [answers to common questions](https://github.com/gessocms/gessocms/blob/main/docs/LICENSE_FAQ.md) about it, which no lawyer has reviewed yet.
