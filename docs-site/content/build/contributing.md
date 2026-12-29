+++
title = "Help with Gesso"
description = "Set it up, find something to do, and send a change."
weight = 83
[extra]
group = "The project"
+++

1. **Find something**
   [Good first issues](https://github.com/gessocms/gessocms/blob/main/docs/GOOD_FIRST_ISSUES.md) are described so that you can begin.
2. **Set it up and make the change**
3. **Run the checks and open a pull request**

## Setup

You need Rust (see `rust-toolchain.toml`) and Node 24.

<!-- not run: the CI does all of it, in .github/workflows/ci.yml -->
```sh
cargo build
cargo test

cd editor
npm ci
npm run dev
```

These docs are in `docs-site`. [Its README](https://github.com/gessocms/gessocms/blob/main/docs-site/README.md) says how to build and check them.

## Working on a change

1. Pick an issue or open one. Say you're on it so nobody duplicates the work.
2. Branch from `main` and open a pull request.
3. Keep PRs small and focused on one thing.
4. Add tests. Rust unit tests go next to the code. Browser tests use [e2e](https://github.com/e2e-inc/e2e), see `e2e/`.
5. Before pushing, run:

<!-- not run: the CI does all of it, in .github/workflows/ci.yml -->
```sh
scripts/check.py --plan   # only says which checks your change needs
scripts/check.py          # runs them
```

[CONTRIBUTING.md](https://github.com/gessocms/gessocms/blob/main/CONTRIBUTING.md) says more about it. New texts of the editor go into its catalogue: run `node scripts/words.mjs` there, and [translate them](#languages-of-the-editor). Changes of the docs need [Zola](https://www.getzola.org/) 0.23.6.

## Languages of the editor

The editor is in English, Portuguese (Brazil) and Spanish. The two translations have not been read by a native speaker yet, and we would be glad if you did. Correct the second text of a pair in `editor/src/words/pt-BR/` or `editor/src/words/es/`. `GLOSSARY.md` in the same folder has the word for each thing. If a word is wrong everywhere, change it there too. The first texts of a new site are in `templates/words/` and in `crates/gesso-core/src/sections.pt-BR.json` and `sections.es.json`: English on the left, the translation on the right.

A change that adds or rewrites an English text also needs its translations, or `npm test` fails. In `editor/`:

<!-- not run: changes the catalogue of the editor -->
```sh
node scripts/translate.mjs                  # what is missing or no longer fits
node scripts/translate.mjs es > todo.json   # these texts, to fill in
node scripts/translate.mjs es todo.json     # put them into the catalogue
node scripts/translate.mjs --tidy           # take out what nothing shows any more
```

What stands in braces, such as `{name}`, is filled in and stays as it is. If you do not speak the language, say so in the pull request.

For a new language, add a line to `editor/src/words/languages.ts` and a folder with a `GLOSSARY.md`. The commands above list everything there is to translate. It adds about 1.5 MB to the program.

## Where things live

- `crates/gesso-core`: domain model, no I/O
- `crates/gesso-db`: SQLite, migrations
- `crates/gesso-server`: HTTP, API, publishing
- `crates/gesso`: the `gesso` command, which calls `gesso-server`, and the tests that run it
- `editor/`: the editor UI
- `docs/ARCHITECTURE.md`: module boundaries and the data model
- `docs-site/`: this documentation site
- `Dockerfile`: the release-shaped container image

Issues are split so each owns its own files. Shared files (router assembly, migrations list) get small, additive edits. Do not reach into another issue's tree unless the change cannot live anywhere else.

## Security reports

Vulnerabilities go through private GitHub advisories, not public issues. See [Security](@/run/security.md).

## License

By contributing you agree your work is licensed under AGPL-3.0-only. The repository has [answers to common questions](https://github.com/gessocms/gessocms/blob/main/docs/LICENSE_FAQ.md) about it, which no lawyer has reviewed yet.
