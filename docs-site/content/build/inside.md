+++
title = "How Gesso works inside"
description = "The map for people who change the code: crates, editor, how an edit is saved, and what happens at a request."
weight = 70
[extra]
group = "Most asked for"
+++

This is the map for people building GessoCMS. It follows `docs/ARCHITECTURE.md` in the repository. That file is the source of truth for implementers; change it in a PR when reality disagrees.

## Goals that shape the design

- **One binary.** Server, editor UI, migrations and publish engine ship as one `gesso` executable.
- **Zero setup.** One SQLite file. No other database is supported or planned: one engine keeps the program small, and every query is tested against the only one there is.
- **Fast for visitors.** Published sites are static HTML. The server is not in the request path for visitors unless they use the content API, hosted forms, or opt-in metrics.
- **Safe by default.** Strict headers. Small attack surface. Programs of add-ons run without files or network.
- **Parallel work.** Modules have clear owners so several people can build at once without merge conflicts.

## Layout

```
gessocms/
  crates/
    gesso/          the 'gesso' command: one line that calls gesso-server.
    gesso-addon/    for whoever writes the program of an add-on in Rust.
    gesso-core/     domain model and rules. No I/O.
    gesso-db/       storage. SQLite, migrations, repositories.
    gesso-pictures/ reads pictures and writes them in the sizes of a site. No I/O.
    gesso-render/   page tree → static HTML/CSS, sitemap, folder writer.
    gesso-server/   everything the command does. HTTP, auth, API, publishing, media.
  editor/           editor UI (Preact + TypeScript + Vite)
  e2e/              browser tests
  templates/        starter page trees (JSON), their pictures and their made-up facts
  assets/brand/     the logo: mark.mjs is the source, make.mjs writes every file made from it
  docs/
  docs-site/        this documentation site
  Dockerfile
```

Dependencies point one way:

```
gesso ──▶ gesso-server ──▶ gesso-db ──▶ gesso-core
                │                           ▲
                ├──────────▶ gesso-render ──┘
                ├───────────────────────────┘
                └──────────▶ gesso-pictures
```

`gesso-core` never depends on the others. If a rule needs the database, it still belongs in core as pure logic, and db only loads and saves.

## Modules

### `gesso-core`

- `content`: sites, pages, the layout tree (nodes), collections, fields, collection items. `Target` names a page or an item; everything a draft goes through (changes, versions, approvals, schedules, comments) works on a `Target`, never on a page alone.
- `content::address`: every rule for paths, routes, reserved names and old addresses, and how a slug is made of a title. `content::value`: field values, their checks and the conversions between types. `content::binding`: how a node takes its content from a collection, and which connections are allowed.
- `roles`: named permissions, and the roles that hold them.
- `changes`: the patch format used by undo, named versions, and suggestions by AI.
- `blocks`: the blocks a page is made of, from `blocks.json`: names, properties, what counts as content and what an agent may set. `css`: the styles a block can have, from `styles.json`, and the prefixes for screens, dark mode and states with the functions a value may use, from `grammar.json`. `design`: the names for the look of a site, from `design.json`. The editor reads the same files, so a block, a style or a name is described once.
- `parts`: shared parts, and how their blocks take the place of the block that stands for them. `sections`: the ready-made sections in `sections.json` and `insert_section`, the edit that names one. Both are tested with the same cases as their copies in the editor. `icons`: the drawings of the icon block, with their licences in `icons.LICENSE`.
- `merge`: move a patch onto a tree that others changed, or list where the two collide.
- `names`: what a name that somebody chose may contain, for members, guests and notes.

### `gesso-db`

- Connection and migrations (`migrations/NNNN_name.sql`). WAL, foreign keys on, pool of 5 (1 for in-memory).
- Repositories: `sites`, `pages`, `collections`, `users`, `media`, `versions`, plus passwords, account devices, dashboard, appearance, forms, metrics, schedules, approvals, comments.
- `targets` reads and writes a draft whatever it is (page or item). `addresses` answers whether an address is free. `bindings` checks connections to collections. `listing` is the table of items.
- `wake` tells workers in this process that a table they wait for has changed: SQLite names the table of every row that is written, and the end of the `turn` rings, once SQLite is done, also when the request was cut off. Whoever writes need not know who waits.
- sqlx macros with checked-in `.sqlx/` offline data.
- Rule: **one migration file per issue**, numbered so files never collide.

### `gesso-pictures`

Decodes JPEG, PNG, WebP and GIF within limits, and encodes them again in the sizes of a site. Only pixels go in and out. It is a crate of its own because the release builds the server small and this fast (`[profile.release]` in `Cargo.toml`): keep generic functions out of what it offers, since those are built by the crate that calls them.

### `gesso-render`

Turns a page node tree into static HTML and CSS. No JavaScript by default. CSS is atomic and inlined. Images get `width`/`height`, `srcset`, and `loading="lazy"` except the first image. The `poster` of a video takes one address, so it gets the largest version of up to 1600 pixels, unless that is a larger file than the original. `resolve.rs` puts items into lists and connected nodes (`Resolver::resolve`: a tree in, a tree without connections out); `format.rs` writes dates and numbers. Writes `robots.txt`, `404.html`, `sitemap.xml` when the site has a public address, optional `_redirects`, and copies used media. `room.rs` works out from columns and widths how wide a picture is shown, for its `sizes`. `lookup.rs` writes the files of the search box: words in the order of the alphabet with the pages that have them, dealt out so that a visitor loads only the few a question needs and a change writes only a few again.

`richtext.rs` cleans rich text by the list in `richtext.json` and writes it, with its pictures and embeds, in the look of `richtext.css`. `files.css` is added only to pages with a video, a recording or a file in their text, and `parts.css` only to those with a gallery, a callout, text that folds out or a button. The editor reads the same files. `gesso-db` calls it when an item is created or changed (`gesso_db::items`), which covers the editor and imports. A restored backup keeps the text it held; pages and the public API clean it when they read it.

Input types are prefixed (`RenderNode`, `RenderPage`, `RenderSite`) so they do not collide with `gesso-core`.

`src/base.css` and `src/embed.css` are the only defaults every published page has. The editor canvas imports the same two files, so change defaults there and nowhere else. `src/blocks.css` has the rules of icons, videos, lines, fold-out texts, logos and menus; a page gets those of the blocks it has. `src/theme.rs` works out the `--site-*` colors from the theme, with a contrast of at least 4.5:1 for text; `editor/src/pages/themeColors.ts` repeats the sum for previews and both are tested against the same values. `src/shell.rs` draws the site header, footer and menu with `src/shell.css`, for published pages, the 404 page and the canvas. Styles may carry a `tablet:` (768 px and narrower) or `mobile:` (480 px and narrower) prefix; they become media queries after the plain styles, phone last. Then come `dark:` and the states, in the order of `grammar.json`. `src/dark.rs` is what a page needs in dark mode besides the names: colors become `light-dark()` pairs, and blocks with a fixed background stay light. `editor/src/canvas/night.ts` works out the same for the canvas, and both run the cases of `tests/canvas_cases.json`. `src/modes.rs` is the switch for visitors; its script is only on pages that have it.

### `gesso`

The package of the command, and nothing but `main`. The last step of a release build joins all crates and is built like this package: for speed, while `gesso-server` is built to be small. The tests that start the program as an operator does are here.

### `gesso-server`

- `http`: router, CSP, CSRF, rate limits, errors, graceful shutdown. `gate::decide` alone says which limit a request counts in and whether it is refused before that. A new address that other websites may use has to be named there; everything else is only for the editor.
- `auth`: email and password accounts, two-step sign-in (`totp`), optional passkeys, recovery keys, reset links and `gesso reset-owner`, sessions, invites, lockout, first-run setup token. `oidc` speaks to an identity provider: `provider` (its description, keys and tokens), `token` (checks an ID token), `rules` (from claims to a role). Its keys are read for every sign-in and nothing is kept in memory. `caller` says whom a limit counts against and `places` shares out costly work; a new way to sign in uses both. `guard` counts a session as used only when the editor says that a person did something (`tellUse` in `editor/src/api/signed.ts`). `still_in` looks at a changing request once more when its body is there. A handler that writes for somebody opens its transaction with `AuthUser::begin`, which asks a last time; `asked_tests` fails for one that does not.
- `content`: editor REST for sites (`editor_routes`), collections, fields and templates (`schema`), items (`items`) and the trash (`trash`). `content::presence`: who has a page or an item open and the 409 for edits that collide. `subject`: the extractor that reads a page or an item from the address of a route, so both share one handler.
- `dashboard`: page library, activity, calendar, publishing analytics.
- `collaboration`: comments, mentions, open comments of a site. `notify` tells people, `mail` sends the email queue.
- `share`: preview links and what guests see behind one: a bar, the draft in a frame, comments. `share/words.rs` has its texts. `publish::draft::guests` renders the draft and keeps other drafts out. `gesso_db::links` asks for the permission of the maker again on every request, and once more after the request has waited in `heavy`. `share/news.rs` holds the one rule for how the team hears about comments of guests, in the bell and by mail.
- `policy` / `reviews`: required approval, the audited bypass, and requests for changes that have no draft.
- `audit`: the owner screen and CSV export of the audit log.
- `secretbox`: encryption of saved secrets, and the server key.
- `seo`: draft metadata, redirects, link targets.
- `appearance`: theme, menu, site header and footer. `appearance/design` holds the names for colors, sizes, spaces, corners, text styles and buttons; `appearance/around` says which shared parts stand around every page, and turns the header and footer components of older documents into parts. `appearance/overrides` finds pages whose own font or colors hide the theme. A document without `look` is from before the site header and renders as it always did (`publish/tests/before_themes`).
- `extensions`: the first-party ones (RSS, llms.txt, JSON-LD, TOC, reading time, home link, and others).
- `locations`: the add-on for a chain, off by default. `gesso_db::locations` has its tables, `gesso_core::places` says which locations something is for (`all`, `except` or `only`, by group or by name) and `gesso_core::local` what a change does. Head office's changes are never written into the entries: `publish/locals.rs` puts them into the values while a build reads them, so taking one back is deleting nothing. `gesso_render::local::fit` leaves out of a page what is not for its location and adds what that wrote, and `fill_values` puts `{town}` and others into texts. What a location shows besides its own values is in the key of its pages, so only pages that changed are made again. `canvas` fills the blocks about a location while somebody designs, `table` is the CSV file, `offers` the services with the questions of locations. A site without the add-on is asked one short question per build.
- `forms`: editor CRUD and public hosted forms.
- `metrics`: opt-in page views and Core Web Vitals. What visitors send while one of them waits for a turn to write is stored in one transaction, with one wait for the drive, and each is answered after it.
- `site`: serves the published folder (compression, ETags, ranges, per-site policy) and writes what a publish adds to it (fonts, `_headers`, the page-view script).
- `graphql` / `api_rest`: published content API.
- `media`: sniff, re-encode, WebP versions, SVG sanitize, usage, replace-in-drafts.
- `templates`: `templates/*.json`, each with a theme, menu, pages and sample items. `{site}` in a text is the site name and `{today-N}` or `{today+N}` a date. Their pages use theme variables, never a font or color of their own; tests check it.
- `publish`: snapshot publish/unpublish, schedule worker, approvals, the managed static export and `gesso publish --out`. `jobs` runs rebuilds one at a time in the background and merges requests that arrive meanwhile. `jobs::owe` is the one way to ask for a rebuild: call it before the commit and `pay` after it. Dropped without that, because the request ended or something failed, it asks for the rebuild by itself. `build` gives each page a key made of everything its HTML depends on and renders only pages whose key changed; the result is the same, byte for byte, as a full build. `out_dir` swaps the finished folder in with one rename. `archive` freezes a copy of the site with hard links for the zip, and what a deploy has to send. `redirects` answers old addresses with a 301.
- `publish::releases`: a group of drafts and changes with one review, one plan, one publish and one way back. It calls the same steps as publishing one draft, inside one transaction: all of it or nothing. `publish::ends` takes something offline on a day, and `publish::calendar` moves a day. One alarm of the schedule worker waits for all three.
- `stream`: `GET /api/editor/stream`, server-sent events for open tabs. One task reads each open draft once for everybody who has it open, woken by writes (`gesso_db::wake`) and not by a clock. It ends with the last listener. In the editor `src/api/stream.ts` keeps one connection for a visible tab, and screens go back to asking when there is none.
- `site`: serve `{data_dir}/public` (or `--public-dir`) at `/`.
- `host`: what whoever runs the server needs. `health` answers monitors, `switch` closes the site to changes or to visitors (the owners' pair is in the database, the server's in `switch.json`), `moving` takes a whole site in on the first screen, `erase` deletes everything. Both need the server out of the way: `leave` stops it, does the work and starts it again in the same process.
- `deploy`: owner adapters (Cloudflare Pages, Cloudflare Workers, Netlify, S3/R2, webhook) that send only files the host is missing. `deploy_files` remembers what a bucket received. Which files the host lacks is asked each time; `publish::archive::glance` lists the site for that without a copy of it, and only what will be sent is frozen. When some of that changed since the list was made, the deploy starts over with a new list, and the second time with a copy of the whole site, so a host always gets the site as it was at one moment. `publish::known` keeps the hash of each file in memory by its path, size, times and number on the disk, so an automatic deploy reads only what may have changed. Whatever is not certain is read again, and everything is after a restart, for **Deploy now**, for a changed target and once a day. A Worker (`worker.js`) only stands in front of files that are too large for it and streams them from R2.
- `ai`: bring-your-own-key proposals. The edits in an answer go through `suggest`. `egress` is the guard for every call to another server, and `names` looks up hosts for it: every feature has places of its own, a person has one at most, and a lookup keeps its place until it has really ended. The rule is at the top of `names.rs`. Whoever calls another server takes `ResolverFor::feature` for what the feature does by itself and `ResolverFor::person` for a host that somebody just chose, and never looks a name up another way. `EgressError::Busy` means that the host was not asked: say so, do not remember it, and do not count it as an attempt. `Feature::SignIn` is there for signing in with a provider: `feature` while somebody signs in, `person` while an owner sets it up.
- `webhooks`: stored deliveries, signed and retried. `message` words events for Slack and Discord.
- `suggest`: the one service behind suggestions, for the AI of the editor and for connected apps. `outline` writes a page or an entry as short lines with a name for each block, `edit` reads edits at addresses (`/pricing#0aww`, `posts/my-post#title`) and `build` new blocks, both against one validator (`value`). `change` stores all of a call or nothing, as a change set (`gesso_db::change_sets`), and `decide` keeps, discards, expires or publishes it. `refusal` holds the codes. Words for apps are in `say`, and what there is to build with comes from the registry in `told`. Nothing in it knows how a call came in.
- `connect`: AI apps at `/mcp`, with keys and OAuth. `mcp` reads the messages of both protocol generations, checks token, limits, level and names, and calls a tool; `tools` says what a tool is and lists them; `oauth` has the endpoints for apps and `clients` fetches the documents they describe themselves with; `routes` is the part for signed-in people. It never sends the browser on without a click; `bridge` is `gesso mcp`. The ten tools are described in `connect/tools.json`, which a test compares with the code and the route; `get_site`, `read`, `write` and `files` hold them, and what they do is in `suggest`. Every call loads the person and their rights anew. Nothing runs between calls: ended rows are removed when others are written. The tables are in `gesso_db::connections`. A level is offered only when a tool has it. `connections::Apps` says what happens to them where other sessions end.
- `versions`: change log and named versions (including GET preview).
- `import`: zip of HTML and CSS. No remote fetches.
- `import::migrate`: readers and planner for exports of WordPress, Ghost, Webflow, CSV, JSON, Markdown folders and feeds. `wordpress::builders` turns the data of page builders into blocks, and `places` makes one site with locations out of many websites.
- `import::jobs`: imports as jobs, in the tables `import_jobs` and `import_entries`. An upload only stores the file; one loop reads files, one writes to sites. `entries` lists what a plan makes before `run` begins, and each batch of work commits together with the entries it settles, so a job goes on after a restart and `undo` knows what to delete. The entries say what was made, not what is there now: every batch asks again for the rights of whoever acts, the approval the site asks for, and what is public and edited. Background work begins once the server accepts connections. A job that was cut off by a crash is started once more, after 20 seconds, and then ends as failed; a normal stop does not count. `layout` makes the templates and lists of new collections, `look` the menu and header. The files of a job are in `{data_dir}/imports/{id}`; they stay up to 30 days while files are missing or public entries are still drafts, so that `run` can go another round and `run/fill.rs` can put late files in. A removed import that was carried out is only hidden: its entries tell the next plan what is here already.
- `editor_assets`: `/editor`.
- `alarm`: how a worker sleeps. It asks the database when the next thing is due and waits in `Alarm::wait`, which also ends when one of its tables changes. Once a minute, all workers at the same moment, it asks again, because the clock can be set, the computer can sleep and a script can write to the database. A new worker uses this and never an interval of its own; `scripts/footprint.py` shows when something runs while nothing is due.
- `room`: how much memory the server or its container has, for defaults that fit a small one.
- `addons`: add-ons from others. Files and their check, the programs (wasmi), and what they answer.

`GET /` serves the published site when `index.html` exists in the public directory; otherwise it redirects to `/editor/`. `/healthz` returns `ok`. A schedule worker runs beside the HTTP server and publishes due pages, then rebuilds the public directory.

### `editor/`

- `src/shell`, `src/canvas`, `src/layers`, `src/panels/{design,content,ai}`.
- `src/look`: Colors and fonts, with the names, the styles and the page that shows a draft of them. It merges `design.json` of `gesso-core` with what the site says itself, as the server does. `editor/plugins/styles.ts` turns `styles.json` and `grammar.json` into the check that the panel and the canvas run, so all three take the same styles.
- `src/pages`: dashboard, calendar, comments, what waits, forms, analytics, SEO, team, extensions, review.
- `src/imports`: the import screens, loaded with the first visit to **Import**. The server works out every plan; `Review.tsx` sends one change of the choices at a time and shows the plan that comes back.
- `src/state`: document store. `store.ts` can only show a page; `edits.ts` adds editing and undo.
- `src/api`: `persist.ts` is the save queue, `saves.tsx` connects it to the page, the status in the top bar and presence. Both load as `assets/saves.js` before a page opens, not with the first paint.
- `src/richtext`: the writing editor (ProseMirror), loaded as `assets/richtext.js` with the first rich text field. `html.ts` reads and writes the same HTML as the server, and `agree.test.ts` runs both against `crates/gesso-render/tests/richtext_cases.json`. `Lazy.tsx` is what other panels import.
- `src/auth`: sign-in gate, account, password, optional passkeys.

## Frontend stack

Preact (~4 KB gzipped) plus Vite. The editor is an app, not a content site, so there is no SSR. The production build is embedded with `rust-embed`, one brotli copy of each file; gzip is made when a browser asks for it, as over plain http. Canvas inline style/script hashes are baked into CSP at compile time.

The canvas is a document of its own, `/editor/canvas.html`, in a sandboxed iframe with its own policy. It draws the draft with the published stylesheet and gets the rest of the page (theme, web font, header, menu, footer, collection items) from `GET /api/editor/pages/{id}/canvas`, which runs the publishing code. Which items a list shows is asked in `publish::stock`, as for a preview and a single page that is published: it finds them by index or by their short values, and only those on the page are read whole. Marks that only the editor needs are kept in `CHROME` in `src/canvas/frame.ts`. `e2e/tests/canvas-parity.e2e.ts` publishes every starter and compares each element's box, colors and font with the canvas at 390, 768 and 1280 px; more than 1 px apart fails.

Rich text on the canvas goes through `richNodes` in `src/canvas/rich.ts`, which reads `richtext.json` and gives it the form `richtext.rs` publishes, in the look of `richtext.css`. Both sides are checked against the `published` cases in `crates/gesso-render/tests/canvas_cases.json`. Embeds in blocks and in rich text share one card. Text with blocks (`BLOCKS`) is edited in the writing editor, not in place.

### Saving edits

`store.apply` changes the document at once and hands the patch to the save queue of that page. The queue joins patches, writes itself to `localStorage` (`gesso:q:<page>:<client>`), and sends one batch after a pause of 500 ms or when a gesture ends. A batch leaves the queue only when the server acknowledged it. Network errors, 408, 429 and 5xx are sent again with the same batch id; only a refusal or a conflict stops the queue, and then the user decides. A tab holds a Web Lock named after its client id, so the next tab can tell which journals were left behind and send them.

Code that writes to the open page in another way (AI keep, version restore) goes through `host.enqueuePersist`, which runs it after waiting edits and passes the revision to send. Code that only needs the saved draft (publish, preview, comments) awaits `host.flushPersist`.

## Data model

IDs are ULIDs stored as text. A page layout is a JSON tree of nodes (`section`, `container`, `heading`, `text`, `image`, `button`, `link`, `collection-list`). Collection items store field values in JSON, checked against `fields`: loosely in a draft, fully when it is published. Every canvas edit is a **change** (a patch). A **version** is a named snapshot. AI writes `source = ai`, `status = proposed` until keep/undo.

Each draft has a `revision` that a trigger raises on every write, whatever code made it. `edits` keeps the last 500 writes per page or item: who, which editor tab, the batch id, and which fields changed. A save names the revision it was made on. `changes::save` checks and writes in one transaction: it moves the patch past writes by others that touch other fields, or stops with a conflict. A batch id is applied once, so a retry after a lost reply is safe. Code that changes a tree outside this path must use `pages::update_by` or `items::update_by` inside `begin_immediate`, with the draft read in that same transaction.

`publish::seen` holds the one rule for what goes online. A person publishes what they were shown: `checks` gives a token for each draft, and `Shown::admit` compares it with the draft inside the transaction that publishes. Without a token it lets through only what has nothing to tell. Putting a snapshot online needs the `Cleared` that it returns, so no route can leave the question out. `pending` notes in `text_authors` who wrote each text of a draft, by a mark of the text itself. Whatever brings a text back finds its authors there, and so does a copy of a block, by one mark of everything the block says (`$words`). A plan (`schedules`) keeps the snapshot it was made for, with its authors, whatever happens to the draft later; `older_plan` in `standing` says that the two differ. `menus::follow_in` keeps the menu in step with addresses of drafts. `days` keeps apart which imported dates are whole days.

An item is edited, published, scheduled, reviewed and versioned like a page. To the change format it is a tree of one node whose properties are its fields, plus `$slug` and `$seo.…`. `items` holds the draft beside a copy of the live version; `status` is worked out from that copy. A page with `page_kind = 'item_template'` lays out the items of one collection. It is edited and published like a page but has no address, and lists of pages leave it out.

All addresses of a site go through `gesso_db::addresses`: pages, items (`{route}/{slug}`), old addresses and reserved names. `redirects` maps an old address to a page or an item, so it follows later renames. What is in the trash keeps its rows, but they lead nowhere and are in nobody's way.

Users have a unique `name`, an optional unique `email` (password sign-in), and a display name. Secrets (session tokens, invite tokens, recovery keys, WebAuthn challenges) are stored as SHA-256 only. Media rows are keyed by content hash.

## Requests

| Who | Path | Role |
| --- | --- | --- |
| visitor | static files at `/` from the managed public directory | no editor logic |
| visitor | `/api/v1/…`, `/graphql` | read-only published content |
| visitor | `/forms/{id}`, `POST /metrics/{site}` | public, origin-checked |
| operator | `GET /metrics` | owner, loopback without forwarded-client headers, or `GESSO_METRICS_TOKEN` |
| visitor | `/media/{name}` | cacheable files |
| guest | `/_preview/{secret}/…` | a draft, for whoever has the link; writes origin-checked |
| editor | `/editor` | embedded UI |
| editor | `/api/editor/…`, `/api/auth/…` | session; writes CSRF-protected |

`/editor/` and `/api/` stay on the process. The public site is the files in `--public-dir` (default `{data_dir}/public`). You can still export a folder with `gesso publish --out` or download a zip from the editor.

## Security baseline

Editor CSP with no `unsafe-inline` (canvas hashes only), a CSP per published site worked out from its content, CSRF on editor mutations, origin checks, per-IP rate limits, login lockout, AI egress allowlist, upload sniffing and re-encoding, SVG sanitization, encrypted AI keys, audit log. An import fetches files only from hosts that a person confirmed, and only from public addresses. How releases are built and signed is in [`docs/RELEASING.md`](https://github.com/gessocms/gessocms/blob/main/docs/RELEASING.md). See [Security](@/run/security.md).
