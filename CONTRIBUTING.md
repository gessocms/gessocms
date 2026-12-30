# Contributing

Thanks for wanting to help. Keep changes small and tested.

## Goal

GessoCMS should be fast, small and hard to attack. When a change has two ways to do it, pick the faster and safer one. If you had to trade one for the other, say so in the PR.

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

1. Pick an issue or open one. New here? Look at [good first issues](docs/GOOD_FIRST_ISSUES.md). Say you're on it so nobody duplicates the work.
2. Branch from `main` and open a pull request.
3. Keep PRs small and focused on one thing.
4. Add tests. Rust unit tests go next to the code. Browser tests use [e2e](https://github.com/e2e-inc/e2e), see `e2e/`.
5. While you work, run the checks that your change needs:

```sh
scripts/check.py --plan   # only says which
scripts/check.py
```

6. Before a merge, everything has to pass, with the browser tests:

```sh
scripts/check.py --all
```

It needs Python 3.11, and `npm ci` once in `editor/`, `e2e/`, `website/` and `packages/client/`.

Performance: [docs/BENCHMARKS.md](docs/BENCHMARKS.md). Pull requests run `scripts/bench.sh --mode ci` and `scripts/footprint.py`.

Changed `install.sh`, a workflow, or something in `deploy/` or `bench/`? Run `bash .github/scripts/check-release.sh`.

People notice the change? Add a line to [CHANGELOG.md](CHANGELOG.md) under "Unreleased".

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
- `crates/gesso-db`: SQLite, migrations. One that is on `main` never changes, a new one gets the next number: a site that ran the old text would not start any more
- `crates/gesso-pictures`: reads pictures and writes them in the sizes of a site, built for speed
- `crates/gesso-render`: page tree → static HTML/CSS, sitemap, output-folder writer
- `crates/gesso-server`: HTTP, API, publishing
- `crates/gesso`: the `gesso` command, which calls `gesso-server`, and the tests that run it
- `packages/client`: the TypeScript client for the APIs of a site, MIT
- `editor/`: the editor UI
- `docs/ARCHITECTURE.md`: module boundaries and the data model
- `docs/RELEASING.md`: version numbers, and how a release is made and checked
- `bench/`: the comparison with other systems

## Behaviour

[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) says what we expect of each other and where to report a problem.

## License

By contributing you agree your work is licensed under AGPL-3.0-only. Common questions: [docs/LICENSE_FAQ.md](docs/LICENSE_FAQ.md).
