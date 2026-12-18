# Contributing

Thanks for wanting to help. GessoCMS is pre-alpha, so things move fast and some parts are still sketches.

## Goal

GessoCMS aims to be the fastest and most secure CMS. When a change has two ways to do it, pick the faster and safer one. If you had to trade one for the other, say so in the PR.

## Setup

You need Rust (see `rust-toolchain.toml`) and Node 24.

```sh
cargo build
cargo test

cd editor
npm ci
npm run dev
```

## Working on a change

1. Pick an issue or open one. Say you're on it so nobody duplicates the work.
2. Branch from `main` and open a pull request.
3. Keep PRs small and focused on one thing.
4. Add tests. Rust unit tests go next to the code. Browser tests use [e2e](https://github.com/e2e-inc/e2e), see `e2e/`.
5. Before pushing, run:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Performance: [docs/BENCHMARKS.md](docs/BENCHMARKS.md). Pull requests run `scripts/bench.sh --mode ci`.

## AI agents

If a PR is written by an AI agent, end its description with one line in the format `Built by <agent name>`, for example:

```
Built by Claude Code
Built by a cloud agent
```

AI code reviews end with this line, as the last line of the review summary:

```
Reviewed by Severino/samwise (AI code review) · GessoCMS
```

Don't add an "ai-generated" label.

## Where things live

- `crates/gesso-core`: domain model, no I/O
- `crates/gesso-db`: SQLite, migrations
- `crates/gesso-render`: page tree → static HTML/CSS, sitemap, output-folder writer
- `crates/gesso-server`: the `gesso` binary, HTTP, API, publishing
- `editor/`: the editor UI
- `docs/ARCHITECTURE.md`: module boundaries and the data model

## License

By contributing you agree your work is licensed under AGPL-3.0-only.
