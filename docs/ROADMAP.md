# Roadmap: the 4-week alpha

Target: a usable alpha in about 4 weeks. Cloud coding agents build in parallel, one issue per PR into `main`. Code review and QA are separate from building.

The editor, passkeys, media, the change log and named versions, the AI tab (`--secret`), static publish (`gesso publish --out`), the public REST and GraphQL API, and the HTML/CSS zip importer are on `main`. WASM plugins, Postgres, and a tagged release are not.

## Week 0: setup (done)
- Repo, README, AGPL-3.0 license, security policy, contributing guide.
- Cargo workspace: `gesso-core`, `gesso-db`, `gesso-server`. Editor skeleton in `editor/`.
- CI: fmt, clippy, tests, editor lint and build.
- Brand files in `assets/brand/`.

## Week 1: core
- The `gesso` binary with config and one-command start.
- SQLite schema and migrations for the content model.
- Passkey login, sessions, owner/editor/viewer roles.
- Pages, collections, fields, items.
- Media uploads with resizing.

## Week 2: editor
- Canvas that shows the real page; click to select.
- Design tab: spacing, type, color, layout.
- Content tab: collections as rows.
- Layers panel.
- Undo/redo and saved versions.

## Week 3: AI and publishing
- AI tab: one prompt box, bring your own key. The AI proposes a change; keep or undo.
- Static publish to a folder.
- Automatic REST and GraphQL content API.

## Week 4: import and launch prep
- Import a zip of HTML and CSS.
- Docs site, Docker image, 2–3 starter templates, demo video.
- Launch.

## After the alpha
WASM plugins (wasmtime), Postgres, more importers, hosted cloud, multi-site for franchises.

## Parallel work
Issues are split so each owns its own files. Shared files (router assembly, migrations list) get small, additive edits. See the issue list for waves and dependencies.
