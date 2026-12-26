# Roadmap

Target was a usable alpha in about four weeks. That core is on `main`. There is no tagged release yet. A published image registry is not.

## On `main` today

- `gesso` binary: config, SQLite, one-command start, `--healthcheck`, Docker image (distroless, non-root).
- Email and password accounts, optional WebAuthn passkeys, Argon2id hashes, two-step sign-in with a per-role requirement, single-use recovery keys, reset links, multi-device sessions that end after a time without use, a notice for new browsers, sign-in with an OpenID Connect provider that owners can require, with roles by group (no SCIM), five roles built from named permissions and roles of your own, invites, lockout. Owner-only webhooks and extension install/config.
- Visual editor: canvas, layers, Design / Content / AI tabs, undo, a history with the changes marked, and a way back to what is live or was live before.
- Home with what waits for a person and the way to put a new site online, a menu by role, page library, activity, publishing calendar, starter templates (`local-business`, `chain`, `restaurant`, `club`, `event`, `north-studio`, `product-launch`, `blog`, `journal`, `portfolio`, `handbook`, `changelog`, `blank`).
- Pages for items from templates, paged lists, RSS and JSON feeds, an optional search file.
- Collections with templates, a schema designer, lists for ten thousand items with saved views, and an item editor that saves while you type; appearance (theme with accent color, site header and footer, menu that folds on phones, shared components, favicon, webfont, owner-only custom head HTML); eleven first-party extensions (RSS, llms.txt, JSON-LD, TOC, reading time, home link, and others).
- Media: sniff, re-encode, SVG sanitize, JPEG/PNG/WebP variants, search, usage, replace-in-drafts, lossless PNG pass.
- SEO drafts, social cards, canonicals, redirects, checks before publishing.
- Editorial review, required approval per site, scheduled publish, contextual comments and mentions, texts that people suggest, reviewers with a due date, releases, end dates, a calendar to move things in, one list of what waits, notifications in the workspace and by email.
- Audit log with filters and CSV export, durable signed webhooks with retries and redelivery, as JSON or as messages for Slack and Discord.
- For whoever runs a server: moving a site to another server and back, a new password by mail, mail settings for the whole server, details for monitors, a storage limit, closing a site for a while, timed access for support, deleting everything.
- Preview links to a draft or the whole draft site: with an end date, an optional password and comments by guests.
- Many locations, as add-ons: a page for each in one website, or a website for each that follows one brand. One change for all of them, services with exceptions, and what each may write itself.
- Hosted forms; opt-in page views and Core Web Vitals.
- AI tab (bring-your-own-key), static publish (`gesso publish --out` and managed `{data_dir}/public` at `/`), zip export, deploy adapters (Cloudflare Pages, Cloudflare Workers with R2, Netlify, S3/R2, webhook), public REST (`/api/v1`) and GraphQL (`/graphql`), HTML/CSS zip import.
- Docs site at docs.gessocms.com (`docs-site/`, Zola).

## Week 0: setup (done)

- Repo, README, AGPL-3.0 license, security policy, contributing guide.
- Cargo workspace: `gesso-core`, `gesso-db`, `gesso-server`. Editor skeleton in `editor/`.
- CI: fmt, clippy, tests, editor lint and build.
- Brand files in `assets/brand/`.

## Week 1: core (done)

- The `gesso` binary with config and one-command start.
- SQLite schema and migrations for the content model.
- Email/password login, optional passkeys, sessions, roles.
- Pages, collections, fields, items.
- Media uploads with resizing.

## Week 2: editor (done)

- Canvas that shows the real page; click to select.
- Design tab: spacing, type, color, layout.
- Pages tab: pages, and collections as rows.
- Layers panel.
- Undo/redo and saved versions.

## Week 3: AI and publishing (done)

- AI tab: one prompt box, bring your own key. The AI proposes a change; keep or undo.
- Static publish to a folder.
- Automatic REST and GraphQL content API.

## Week 4: import and launch prep (done)

- Import a zip of HTML and CSS.
- Docs site, Docker image, starter templates.
- Launch prep. A tagged release is still pending.

## After the alpha

A first tagged release, the comparison in `bench/` again with the program of that release, and a hosted version.

## Parallel work

Issues are split so each owns its own files. Shared files (router assembly, migrations list) get small, additive edits. See the issue list for waves and dependencies.
