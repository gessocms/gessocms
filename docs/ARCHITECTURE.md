# Architecture

This is the map for people building GessoCMS. Change it in a PR when reality disagrees. The public docs site (`docs-site/`) tracks this file for readers; if they disagree, this file wins for implementers.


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
  gallery/          template files that people gave away, unpacked
  assets/brand/     the logo: mark.mjs is the source, make.mjs writes every file made from it
  docs/
  docs-site/        public documentation (Zola → docs.gessocms.com)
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
- `roles`: named permissions and the roles that hold them (owner, editor, contributor, reviewer, viewer). Handlers call `user.require(Permission::…)`; nothing compares roles. An editor has `Design` when an owner allows it (`users.may_design`). A role of the site's own (`Role::Custom`) holds what its row says; `Access` is what somebody may do, `reach` where: everywhere, or folders of pages, single pages, collections and single items.
- `changes`: the patch format used by undo, versions, and suggestions by AI.
- `blocks`: the blocks a page is made of, from `blocks.json`: names, properties, what counts as content and what an agent may set. `css`: the styles a block can have, from `styles.json`, and the prefixes for screens, dark mode and states with the functions a value may use, from `grammar.json`. `design`: the names for the look of a site, from `design.json`. The editor reads the same files, so a block, a style or a name is described once.
- `guard`: which change of a page needs the permission for the design. It compares the page as stored with the page as it would be, by hash and in one pass, and never trusts the names of the edits.
- `parts`: shared parts, and how their blocks take the place of the block that stands for them. `sections`: the ready-made sections in `sections.json` and `insert_section`, the edit that names one. Both are tested with the same cases as their copies in the editor. `icons`: the drawings of the icon block, with their licences in `icons.LICENSE`.
- `merge`: move a patch onto a tree that others changed, or list where the two collide.
- `suggest`: whether a suggestion still fits the draft, which may have changed since. `zone`: the clock of a site, read from the time zone data in the binary (`jiff-tzdb`), so no system files are needed.
- `names`: what a name that somebody chose may contain, for members, guests and notes.

### `gesso-db`

- Connection and migrations (`migrations/NNNN_name.sql`). WAL, foreign keys on, pool of 5 (1 for in-memory).
- `turn`: SQLite lets one connection write at a time, so whoever writes stands in one line per database file and is served in order. `begin_immediate` gives a transaction (`Tx`), `turn` a connection for single statements. Every write goes through one of them; a test looks for those that do not. Nobody takes a second turn while holding one. Work on many things calls `Tx::pass` between two of them: after 50 ms it stores what is done and lets the others write. What has to stay whole is written to be short, such as a change of the schema, which goes through the items of a collection in parts of 200 with a few statements each. After ten seconds without a turn, the answer is 503 `busy`, and nothing was changed.
- `cost_tests` counts the steps SQLite needs for what runs for every item, page or request, on a small and on a large site. It fails when a query no longer finds an index.
- Repositories: `sites`, `pages`, `collections`, `items`, `users`, `sessions`, `media`, `versions`, `changes`, `revisions`, `redirects`, plus `passwords`, `sso`, `browsers`, `lifetimes`, `account`, `dashboard`, `published`, `schedules`, `ai`, `audit`, `deploy`, `approvals`, `webhooks`, `pending`, `menus`, `days`.
- `usage` answers where a media file or a collection is used: pages, live copies, saved versions, items, appearance, forms, plugins and waiting reviews. Deletion checks, the "used in" list and the "unused" filter all ask it. A new column that can hold such a reference belongs in its `DOCUMENTS`.
- `search` finds words and numbers in the drafts of a site. It keeps no index: rows are read one by one and `gesso-core`'s `find` looks at each. `Room` takes the words out of the stored JSON quickly, `Query::look` says how good a match can be, and only a row that would be shown is parsed for the place (`Query::best`). So `look` may name too much and must never miss; a test with random texts compares the two. A new kind of text belongs in both `texts_of_blocks` or `texts_of_field` and that test. `benches/search.rs` says when an index becomes necessary.
- `targets` reads and writes a draft whatever it is (`Doc::Page` or `Doc::Item`), and names it for lists and messages. `addresses` answers whether an address is free, and if not, what is there. `bindings` checks connections against the collections of the site. `listing` is the table of items: search, filter, sort, pages of results.
- `rights`: every function that writes the blocks of a page takes a `Right`: `Design`, `Content` (compared by `gesso_core::guard`) or `Allowed` with a reason. There is no default, so a new way to write a page does not compile before somebody decided. A block that comes back is looked for in the changes and versions of its page, read one at a time. `design_tests` in the server goes every way as every role.
- `standing` is the only place that decides what visitors see of a page or an item and what waits. Lists, the bar, the overview and the calendar all send its answer. `pending` knows whose changes a draft holds since it was last published, and which drafts of an agent nobody has read. `versions` keeps what was published (20), copies from before a big change (10) and what people named (50), and never drops what is live or the one before it. `published::put_back_in` and `changes` lead back.
- `wake` tells workers in this process that a table they wait for has changed: SQLite names the table of every row that is written, and the end of the `turn` rings, once SQLite is done, also when the request was cut off. Whoever writes need not know who waits.
- sqlx macros with checked-in `.sqlx/` offline data.
- Rule: **one migration file per issue**, numbered so files never collide.

### `gesso-pictures`

Decodes JPEG, PNG, WebP and GIF within limits, and encodes them again in the sizes of a site. Only pixels go in and out. It is a crate of its own because the release builds the server small and this fast (`[profile.release]` in `Cargo.toml`): keep generic functions out of what it offers, since those are built by the crate that calls them.

### `gesso-render`

Turns a page node tree into static HTML and CSS. No JavaScript by default. CSS is atomic and inlined. Images get `width`/`height`, `srcset`, and `loading="lazy"` except the first image. `resolve.rs` puts items into lists and connected nodes (`Resolver::resolve`: a tree in, a tree without connections out); `format.rs` writes dates and numbers. Writes `robots.txt`, `404.html`, `sitemap.xml` when the site has a public address, optional `_redirects`, and copies used media.

`richtext.rs` cleans rich text by the list in `richtext.json` and writes it, with its pictures and embeds, in the look of `richtext.css`. `files.css` is added only to pages with a video, a recording or a file in their text. The editor reads the same files. `gesso-db` calls it when an item is created or changed (`gesso_db::items`), which covers the editor and imports. A restored backup keeps the text it held; pages and the public API clean it when they read it.

Input types are prefixed (`RenderNode`, `RenderPage`, `RenderSite`) so they do not collide with `gesso-core`.

`src/base.css` and `src/embed.css` are the only defaults every published page has. The editor canvas imports the same two files, so change defaults there and nowhere else. `src/blocks.css` has the rules of icons, videos, lines, fold-out texts, logos and menus; a page gets those of the blocks it has. `src/theme.rs` works out the `--site-*` colors from the theme, with a contrast of at least 4.5:1 for text; `editor/src/pages/themeColors.ts` repeats the sum for previews and both are tested against the same values. `src/shell.rs` draws the site header, footer and menu with `src/shell.css`, for published pages, the 404 page and the canvas. Styles may carry a `tablet:` (768 px and narrower) or `mobile:` (480 px and narrower) prefix; they become media queries after the plain styles, phone last. Then come `dark:` and the states, in the order of `grammar.json`. `src/dark.rs` is what a page needs in dark mode besides the names: colors become `light-dark()` pairs, and blocks with a fixed background stay light. `editor/src/canvas/night.ts` works out the same for the canvas, and both run the cases of `tests/canvas_cases.json`. `src/modes.rs` is the switch for visitors; its script is only on pages that have it.

### `gesso`

The package of the command, and nothing but `main`. The last step of a release build joins all crates and is built like this package: for speed, while `gesso-server` is built to be small. The tests that start the program as an operator does are here.

### `gesso-server`

- `http`: router, CSP, CSRF, rate limits, errors, graceful shutdown. `gate::decide` alone says which limit a request counts in and whether it is refused before that. A new address that other websites may use has to be named there; everything else is only for the editor.
- `auth`: email and password accounts, two-step sign-in (`totp`), optional passkeys, recovery keys, reset links and `gesso reset-owner`, sessions, invites, lockout, first-run setup token. `oidc` speaks to an identity provider: `provider` (its description, keys and tokens), `token` (checks an ID token), `rules` (from claims to a role). Its keys are read for every sign-in and nothing is kept in memory. `caller` says whom a limit counts against and `places` shares out costly work; a new way to sign in uses both. `guard` counts a session as used only when the editor says that a person did something (`tellUse` in `editor/src/api/signed.ts`). `still_in` looks at a changing request once more when its body is there. A handler that writes for somebody opens its transaction with `AuthUser::begin`, which asks a last time; `asked_tests` fails for one that does not.
- `content`: editor REST for sites (`editor_routes`), collections, fields and templates (`schema`), items (`items`) and the trash (`trash`). `workspace` is what the list and the writing screen ask besides: saved views, the neighbours of an item, a free address, search over all collections and the CSV file, which is sent while it is read. `kits.json` holds the templates for collections. `content::presence`: who has a page or an item open and the 409 for edits that collide. `subject`: the extractor that reads a page or an item from the address of a route, so both share one handler.
- `dashboard`: page library, activity, calendar, publishing analytics.
- `collaboration`: comments, mentions, open comments of a site. `notify` stores notifications and queues mail; `mail` owns site mail settings, preferences and the outbox worker.
- `policy`: the site approval rule and `Bypass`, the extractor for an owner's audited exception. Every handler that changes live content calls `Bypass::live` or `Bypass::admit`.
- `reviews`: requests for changes that have no draft (whole-item writes, appearance, unpublish, trash, collection and field deletion). Approving applies the stored change.
- `audit`: owner screen and CSV export. Rows are written with `gesso_db::audit::record` in the transaction of the change; `record_edit` keeps one row per sitting of draft saves, `record_failure` one for what an address repeats, and `changes` words old and new values.
- `secretbox`: the server key (`GESSO_SECRET` or `{data_dir}/secret.key`), sealing per purpose, and the startup migration of plain values.
- `seo`: draft metadata, redirects, link targets.
- `appearance`: theme, menu, site header and footer. `appearance/design` holds the names for colors, sizes, spaces, corners, text styles and buttons; `appearance/around` says which shared parts stand around every page, and turns the header and footer components of older documents into parts. `appearance/overrides` finds pages whose own font or colors hide the theme. A document without `look` is from before the site header and renders as it always did (`publish/tests/before_themes`).
- `extensions`: the first-party ones: exporters (RSS, llms.txt, JSON-LD, TOC, reading time, home link, and others), `locations` and `brand`.
- `locations`: the add-on for a chain, off by default. `gesso_db::locations` has its tables, `gesso_core::places` says which locations something is for (`all`, `except` or `only`, by group or by name) and `gesso_core::local` what a change does. Head office's changes are never written into the entries: `publish/locals.rs` puts them into the values while a build reads them, so taking one back is deleting nothing. `gesso_render::local::fit` leaves out of a page what is not for its location and adds what that wrote, and `fill_values` puts `{town}` and others into texts. What a location shows besides its own values is in the key of its pages, so only pages that changed are made again. `canvas` fills the blocks about a location while somebody designs, `table` is the CSV file, `offers` the services with the questions of locations. A site without the add-on is asked one short question per build. An import of a network fills it (`import/jobs/run/places.rs`): who offers what, own prices, own words and own sections are the same rows and fields that somebody writes by hand.
- `brand`: one head office and a website for each location, as separate programs. A shared thing has the same id everywhere. `thing` writes a draft as JSON, named by its SHA-256, without anything of the site it came from. Changes are layers with a reach and a time (`gesso_db::brand::office`); what a location has is folded from them for each question, so taking back is leaving a layer out. `door` answers locations, `news` tells them that there is something, `take` fetches what is missing and puts all of it in place in one transaction, and `sign` holds what is signed: brand, location, a number that only grows, and the question it answers. At a location `brand_kept` says which rows came from head office and what may be done with them; triggers and `gesso_db::brand::check` hold every write to it. `worker` sleeps on an `alarm`. With both add-ons on, a content type travels with what `locations` does with it (`Chain`), `Setup::stay_with` lets nothing override what head office keeps fixed, and in the layout of the locations `{town}` is a field of theirs and never a value of the website (`names_of_in`).
- `forms`: editor CRUD and public hosted forms.
- `metrics`: opt-in page views and Core Web Vitals.
- `site`: serves the published folder (compression, ETags, ranges, per-site policy) and writes what a publish adds to it (fonts, `_headers`, the page-view script).
- `graphql` / `api_rest`: published content API (`/api/v1`, `/graphql`). `api_rest/openapi.json` describes the REST part; a test compares it with the routes, their queries and real answers, and writes `docs-site/content/build/api-reference.md` from it. `api_rest/kept.rs` gives an answer again until something is stored, which it learns from SQLite (`gesso_db::stamp`), so whoever writes does not have to tell it. It holds complete answers to `GET`, never an error. A new route of this API ends with `cached_json` and reads the site and the collections through `AsOf`. `places` shares out the work for the rest.
- `manage`: the management API at `/api/v1/manage`, for programs with a key. `ROUTES` names every address with its scope, parameters and body, and the router is built from it. No route has rules of its own: `Ctx::call` asks the route of the editor inside the process, as the person of the key with the part of their rights that the key has, and the answer is put into the form of the API. `door` finds the key and counts what it asks, `once` keeps the answer of a call with an `Idempotency-Key` for a day, `problem` turns every refusal into RFC 9457. A test compares `manage/openapi.json` with `ROUTES` and with the answers of all other tests, and writes `docs-site/content/build/write-api-reference.md` from it. Keys are rows of `connections`, next to those of AI apps (`gesso_db::api_keys`).
- `cli`: `gesso content`, `schema`, `media` and `types`. They know a site only through the management API, so they work with one on another computer, and never open the database.
- `field_indexes`: counts by which fields public lists are filtered. With the tenth question about one, `gesso_db::field_indexes` gives it an index over the live items of its collection, if there are 1000 or more. It goes with the field. With 100,000 items that took such a question from 33 ms to 1.2 ms.
- `share`: preview links and what guests see behind one: a bar, the draft in a frame, comments. `share/words.rs` has its texts. `publish::draft::guests` renders the draft and keeps other drafts out. `gesso_db::links` asks for the permission of the maker again on every request, and once more after the request has waited in `heavy`. `share/news.rs` holds the one rule for how the team hears about comments of guests, in the bell and by mail.
- `media`: `sniff` names a file by its first bytes and `inspect` checks the whole of a document, recording or video; `upload` spools to disk and commits the row and the file together (`ingest_file` and `ingest_bytes` do the same inside a transaction of the caller); re-encode, WebP versions, SVG sanitize, `serve` with a policy per kind, usage, replace-in-drafts.
- `templates`: `templates/*.json`, each with a theme, menu, pages and sample items. Samples are drafts, marked `items.sample` until somebody changes them. `{site}` in a text is the site name and `{today-N}` or `{today+N}` a date. Their pages use theme variables, never a font or color of their own; tests check it.
- `template_files`: pages as one zip that another site can take over. Nothing in a file is trusted: `open` holds it to sizes, names and paths, `build` makes every block anew with new ids and asks `gesso_core::changes::check_page` whether an edit could have stored it, `fit` finds free names and addresses, `place` writes everything in one transaction, as drafts. `export` sends its own file through `open` and `build` before anybody gets it. `gallery/` holds unpacked files; `gallery_tests` takes each through the same way. `content::page_templates` are pages saved to start others from (`gesso_db::page_templates`).
- `publish`: snapshot publish/unpublish, schedule worker, approvals, the managed static export and `gesso publish --out`. `jobs` runs rebuilds one at a time in the background and merges requests that arrive meanwhile. `jobs::owe` is the one way to ask for a rebuild: call it before the commit and `pay` after it. Dropped without that, because the request ended or something failed, it asks for the rebuild by itself. `build` gives each page a key made of everything its HTML depends on and renders only pages whose key changed; the result is the same, byte for byte, as a full build. `draft` checks a draft and offers the others that visitors would miss with it. `texts` keeps the long texts of a large site in a file without a name during a build, so that memory use does not grow with the content. `steps` decides what goes online first: only files whose content differs are written, those that visitors look for before the others, and a newer request is served between two parts of a large change. `out_dir` moves each file to its place with one rename, and swaps in a whole folder when there was none to change. A build that was cut off leaves the mark `.public.gesso-unfinished`; the next one compares every file with the cache. Copies for a zip or a deploy wait while the mark is there. `archive` freezes a copy of the site with hard links for the zip and for deploys. `redirects` answers old addresses with a 301.
- `publish::releases`: a group of drafts and changes with one review, one plan, one publish and one way back. It calls the same steps as publishing one draft, inside one transaction: all of it or nothing. `publish::ends` takes something offline on a day, and `publish::calendar` moves a day. One alarm of the schedule worker waits for all three.
- `stream`: `GET /api/editor/stream`, server-sent events for open tabs. One task reads each open draft once for everybody who has it open, woken by writes (`gesso_db::wake`) and not by a clock. It ends with the last listener. In the editor `src/api/stream.ts` keeps one connection for a visible tab, and screens go back to asking when there is none.
- `site`: serve `{data_dir}/public` (or `--public-dir`) at `/`. `held` keeps small files that were asked for in memory, 4 MiB at most, and sends one only while the file in the folder is as it was.
- `host`: what whoever runs the server needs. `health` answers monitors, `switch` closes the site to changes or to visitors (the owners' pair is in the database, the server's in `switch.json`), `moving` takes a whole site in on the first screen, `erase` deletes everything. Both need the server out of the way: `leave` stops it, does the work and starts it again in the same process.
- `deploy`: owner adapters (Cloudflare Pages, Cloudflare Workers, Netlify, S3/R2, webhook) that send only files the host is missing. `deploy_files` remembers what a bucket received. A Worker (`worker.js`) only stands in front of files that are too large for it and streams them from R2.
- `ai`: the AI of the editor, with a person's own key. `ask` takes every kind of question at one address and answers with a line of JSON for each thing that happens, so words show while they come and closing the connection ends the question. The model has no tools; `prompt` is what it is told and how its answer is read, and the edits in it go through `suggest`. An answer that does not fit is asked for once more with the exact error. `ai_use` counts tokens for each person and month. A person's own key comes first; `team` is the one that an owner shares, whose limits are taken in one transaction before the provider is asked (`gesso_db::ai_team`). `--allow-local-ai` opts in loopback/LAN for custom OpenAI-compatible servers. `egress` is the guard for every call to another server, and `names` looks up hosts for it: every feature has places of its own, a person has one at most, and a lookup keeps its place until it has really ended. The rule is at the top of `names.rs`. Whoever calls another server takes `ResolverFor::feature` for what the feature does by itself and `ResolverFor::person` for a host that somebody just chose, and never looks a name up another way. `EgressError::Busy` means that the host was not asked: say so, do not remember it, and do not count it as an attempt. `Feature::SignIn` is there for signing in with a provider: `feature` while somebody signs in, `person` while an owner sets it up.
- `suggest`: the one service behind suggestions, for the AI of the editor and for connected apps. `outline` writes a page or an entry as short lines with a name for each block, `edit` reads edits at addresses (`/pricing#0aww`, `posts/my-post#title`) and `build` new blocks, both against one validator (`value`). `change` stores all of a call or nothing, as a change set (`gesso_db::change_sets`), and `decide` keeps, discards, takes back, expires or publishes it. `site` does the same for the menu, the design and redirects, which are online with **Keep**, or asks for an approval. `files` loads pictures of other sites, only when a person keeps them or asks to see one. `review` is what a person reads, with a token of what was shown: what changed since is not kept. `refusal` holds the codes. Words for apps are in `say`, and what there is to build with comes from the registry in `told`. Nothing in it knows how a call came in.
- `connect`: AI apps at `/mcp`, with keys and OAuth. `mcp` reads the messages of both protocol generations, checks token, limits, level and names, and calls a tool; `tools` says what a tool is and lists them; `oauth` has the endpoints for apps and `clients` fetches the documents they describe themselves with; `routes` is the part for signed-in people. It never sends the browser on without a click; `bridge` is `gesso mcp`. The ten tools are described in `connect/tools.json`, which a test compares with the code and the route; `get_site`, `read`, `write` and `files` hold them, and what they do is in `suggest`. Every call loads the person and their rights anew. Nothing runs between calls: ended rows are removed when others are written. The tables are in `gesso_db::connections`. A level is offered only when a tool has it. `connections::Apps` says what happens to them where other sessions end.
- `versions`: change log, versions (including GET preview) and the way back to what is live. How an hour of editing left a draft is kept by the first save of a later hour (`gesso_db::versions::hourly_in`), and the same call thins out: nothing runs between saves. `gesso_core::pick` puts single blocks of a version back.
- `import`: zip of HTML and CSS. No remote fetches and no scripts. `css` reads the rules, `select` finds the elements they are for, and `looks` works out like a browser what every element looks like in three windows (1440, 767 and 390 px); `Looks::style` gives a block only what differs from its published tag and from the block around it. `utilities` writes the rules that the Tailwind script would write in the browser. `html` turns elements into blocks. `e2e/support/ai-pages` has ten pages in the style of AI builders, and `ai-pages.e2e.ts` compares each with its import. Also hosts `GET`/`POST /api/editor/pages`.
- `import::migrate`: exports of other systems (WordPress, Ghost, Webflow, CSV, JSON, Markdown folders, RSS/Atom). `parse` streams a file into an `ImportBundle`, `plan` compares it with a `SiteSnapshot` and touches nothing, `fetch` downloads approved media through the guarded egress.
- `import::migrate::wordpress`: `builders` turns the data of Gutenberg, Elementor, Divi, WPBakery and Bricks into blocks through one `Blocks` (`migrate/blocks.rs`), which also keeps the limits of a page. `forms` and `look` read forms and the theme, `beside` the redirects, Gravity forms and `theme.json` that lie next to an export, and `public` a site that was read at its address. PHP values are read as data by `php`; nothing is ever run. `migrate::places` compares the websites of a network: `facts` finds address, phone and hours, `mask` takes the own words of a place out of its texts, `design` lays pages over each other, and `merge` makes one layout and a list of `Decision`s, whose effects are those of the add-on `locations`. `words` says which lines of an old page a new one lacks. The outlines in `tests/fixtures/import/*.txt` are what somebody read and found right.
- `import::jobs`: imports as jobs, in the tables `import_jobs` and `import_entries`. An upload only stores the file; one loop reads files, one writes to sites. `entries` lists what a plan makes before `run` begins, and each batch of work commits together with the entries it settles, so a job goes on after a restart and `undo` knows what to delete. The entries say what was made, not what is there now: every batch asks again for the rights of whoever acts, the approval the site asks for, and what is public and edited. Background work begins once the server accepts connections. A job that was cut off by a crash is started once more, after 20 seconds, and then ends as failed; a normal stop does not count. `layout` makes the templates and lists of new collections, `look` the menu, the header and the colors of the old theme (`appearance/moved.rs`, which takes off only what it put on). The files of a job are in `{data_dir}/imports/{id}`; they stay up to 30 days while files are missing or public entries are still drafts, so that `run` can go another round and `run/fill.rs` can put late files in. A removed import that was carried out is only hidden: its entries tell the next plan what is here already.
- `editor_assets`: `/editor`. The first page names the files of the screen in its address, from `editor/plugins/screens.ts`, and the version of every script whose name stays the same, so a browser keeps all of them. The build writes both lists (`screens.json`, `kept.json`).
- `webhooks`: `/api/editor/webhooks` and a stored queue of HMAC-signed deliveries. `queue_in` writes a delivery in the transaction of the change; a worker sends, retries and logs it. `message` words events for Slack and Discord. What a person publishes at once waits 30 seconds, here and in `deploy`, so that it can still be called off.
- `backup`: `gesso backup` / `gesso restore`, plus Owner-only `/api/editor/backups`. Restore keeps what it replaces and finishes after a crash from a journal.
- `alarm`: how a worker sleeps. It asks the database when the next thing is due and waits in `Alarm::wait`, which also ends when one of its tables changes. Once a minute, all workers at the same moment, it asks again, because the clock can be set, the computer can sleep and a script can write to the database. A new worker uses this and never an interval of its own; `scripts/footprint.py` shows when something runs while nothing is due.
- `room`: how much memory the server or its container has, for defaults that fit a small one.
- `datadir`: the lock that keeps one process per data directory, file modes, and flushing.
- `startup`: opens and upgrades the database (with a copy first), and turns startup errors into one line of advice.
- `addons`: add-ons that other people made. `gesso-render::addon` reads the file and keeps each template as a tree of known elements, so the page, the canvas and the preview are drawn by one function. `source` loads a file somebody asked for and compares its SHA-256, and keeps it apart until it is installed. `program` runs a WebAssembly module without imports in wasmi with fuel, time and memory of its own. `hooks` gives it pages, entries and files, and `page` takes back only what is known to be harmless. New and changed entries go through `suggest`.
- `crates/gesso-addon` is what authors write such a program with. Nothing here depends on it.

`GET /` serves the published site when `index.html` exists in the public directory; otherwise it redirects to `/editor/`. `/healthz` returns `ok`. A schedule worker runs beside the HTTP server and publishes due pages, then rebuilds the public directory.

### `packages/client`

`@gessocms/client`, the TypeScript client for both APIs, without dependencies and under the MIT licence. `gesso types` writes the types of a site for it. A test calls everything it has and compares the requests with `manage/openapi.json`.

### `editor/`

- `src/shell`, `src/canvas`, `src/layers`, `src/panels/{design,content,ai}`.
- `src/look`: Colours and fonts, with the names, the styles and the page that shows a draft of them. It merges `design.json` of `gesso-core` with what the site says itself, as the server does. `editor/plugins/styles.ts` turns `styles.json` and `grammar.json` into the check that the panel and the canvas run, so all three take the same styles. That list is no part of the first load: until `src/state/patch.ts` brings it, before anything can be edited or pasted, `src/state/guards.ts` only refuses what ends a rule or loads something. The server has checked what is stored, and the canvas checks each style again before it draws.
- `src/pages`: dashboard, calendar, comments, what waits, forms, analytics, SEO, team, extensions, review, settings (mail, deploy, webhooks, audit log, backups).
- `src/publish`: the publish panel, loaded with the first **Publish** that needs a look, and what is said after it.
- `src/collections`: the content workspace, one entry for each screen. `desk.ts` holds an open item: what is typed goes into a save queue of its own before the server knows the item, by an id the editor makes up. `rows.ts` loads a list in blocks around what is on screen. `src/ui/route.ts` keeps screens, searches and filters in the address.
- `src/share`: the dialog for preview links, with its words in `words.ts`. `open.ts` is all that the menus load. `Links.tsx` is the list for a whole site in Settings.
- `src/imports`: the import screens, loaded with the first visit to **Import**. The server works out every plan; `Review.tsx`, loaded as `assets/importReview.js` once there is a plan, sends one change of the choices at a time and shows the plan that comes back. `Moved.tsx` in it asks about the old look, forms and what is different at one location. `Compare.tsx`, loaded as `assets/importCompare.js`, shows an old page beside the new one: `jobs/compare.rs` fetches the old one through the guard when somebody asks, and keeps nothing.
- `src/state`: document store. `store.ts` can only show a page; `edits.ts` adds editing and undo.
- `src/api`: `persist.ts` is the save queue, `saves.tsx` connects it to the page, the status in the top bar and presence. Both load as `assets/saves.js` before a page opens, not with the first paint.
- `src/assist`: what the AI offers outside of its tab. `offer.tsx` is the button that other panels import; it shows nothing without a key, and loads `assets/assist.js` with the first click. `talk.ts` reads the answer line by line.
- `src/richtext`: the writing editor (ProseMirror), loaded as `assets/richtext.js` with the first rich text field. `html.ts` reads and writes the same HTML as the server, and `agree.test.ts` runs both against `crates/gesso-render/tests/richtext_cases.json`. `Lazy.tsx` is what other panels import.
- `src/auth`: sign-in gate, account, password, optional passkeys. `brushShape.ts` (shape and still picture), `brushMotion.ts` (what moves, without a browser) and `brush.ts` (canvas, loaded on demand) draw the brush beside the form. `brushCode` and `gesso_core::brush::code` turn a site name into the same 12 bits; both are tested with `brush_cases.json`. See [the rules](../editor/DESIGN.md#the-brush).
- `src/ui`: controls, `kit.tsx`, `theme.ts` (light or dark), `unsaved.ts`, `fieldErrors.tsx`. All colors are in `src/tokens.css`.
- `src/blocks`, `src/parts`, `src/sections`: the registry, shared parts and ready-made sections, from the files of `gesso-core`.

A form that holds typed input calls `useUnsaved(dirty)`. The person is then asked before the screen changes, the browser goes back or the tab closes; a dialog also asks `mayClose()` before it closes. Whoever changes the screen asks `mayLeave()` first. `useFieldErrors()` shows a refusal at the field the server names in `"field"` and moves the focus there, and shows the rest with `rest()`. So a server rule that is about one value answers with its field. `src/ui/forms.test.ts` finds a form that does not warn or that drops an error. `e2e/tests/screens.e2e.ts` opens every screen in `settingsTabs.ts` at three widths.

`src/versions/describe.ts` words what changed between two page trees. The review of a draft uses it with `GET /api/editor/pages/{id}/comparison`.

Every text of the editor is in `src/words/en`, in one file for each folder of `src`. Code says `t('pages.Site.save')`, and `plugins/words.ts` puts the text itself there when the editor is built, so nothing is looked up while it runs. Write the text in the code as usual and run `node scripts/words.mjs` in `editor/`: it moves the text and makes the name. `checks/words.test.mjs` fails on a text outside the catalogue and on a label (a button, a menu entry, a title) that is new and has no meaning in `checks/labels.json`, or that has a word we no longer use.

### Other languages

Each language is a build of its own, made one after the other by `scripts/languages.mjs`. `dist/pt-BR` and `dist/es` hold only the files that differ from English, about 1.5 MB each, and the program holds them too. `editor_assets.rs` reads the cookie `gesso_language` when it hands out `/editor/`, and falls back to English. So a browser loads one language and nothing about the others, and changing it loads the editor again. English is no larger for it. The initial script of another language has the same limit as English; `check-editor-bundle.sh` measures all of them.

- `src/words/languages.ts` lists the languages. `read` says whether a native speaker has read one; until then the choice under **Account** says so.
- `src/words/<language>/<book>.json` holds `"key": ["English", "translation"]`. The English beside it shows when a text has changed since. `names.json` has the names of blocks, sections, icons, colors and fonts, and `server.json` what the server says. Both go by the English text.
- `GLOSSARY.md` beside them says which word stands for what, and which words are not used. A test reads the table.
- Dates and numbers follow the language of the editor. The plugin puts it into every `Intl` and `toLocaleString`.

The server answers in English, to everybody alike. In another language `src/api/said.ts` stands between `fetch` and the screens and loads `assets/answers.js` with the first answer that has something to say; that puts the translation in, also around values such as `“{name}” is in the trash.` `scripts/server.mjs` finds these sentences in the Rust sources, so a new one is noticed. `checks/server-texts.json` lists the files whose texts the editor never shows. Code that goes by what the server said compares with `asSaid()`.

What a site stores is in the language of whoever wrote it. Names that every site has, such as the color **Text**, are stored in English and shown in the language of the editor (`src/look/called.ts`).

## Languages of a site

`settings_json.lang` is the main language and `languages` lists the others; `gesso_core::languages::Languages` reads both. The address says which language a page is in (`pt-br/sobre-nos`), and the slug of an item does (`pt-br/ola`, at `/pt-br/blog/ola/`). Shared parts and layouts have no address, so `translations.lang` says it for them.

`translations` joins a copy with its original. A copy is a page or an item of its own that keeps the ids of the blocks, and `seen_json` holds a short print of every original text as it was when somebody translated it. From that and the two drafts, `languages::state` says missing, outdated or done for each text; nothing has to be updated when an original is edited. `follow` puts the texts of a translation into the arrangement of its original.

Publishing gives each language a voice (`publish/voices.rs`): the shell, the feeds, the search file and the folder. Lists show items of the language of their page. A site with one language takes none of these paths and its files are the same as before.

For languages written from right to left `gesso_core::mirror` swaps left and right in styles when a page is drawn. The stored design stays as it was made. `editor/src/canvas/mirror.ts` does the same on the canvas, and both read `mirror.cases.json`. Styles of Gesso itself use logical properties.

## Frontend stack

Preact (~4 KB gzipped) plus Vite. The editor is an app, not a content site, so there is no SSR. The production build is embedded with `rust-embed`, one brotli copy of each file; gzip is made when a browser asks for it, as over plain http. Canvas inline style/script hashes are baked into CSP at compile time (`GESSO_CANVAS_SCRIPT_HASH`, `GESSO_CANVAS_STYLE_HASH`).

The canvas is a document of its own, `/editor/canvas.html`, in a sandboxed iframe with its own policy. It draws the draft with the published stylesheet and gets the rest of the page (theme, web font, header, menu, footer, collection items) from `GET /api/editor/pages/{id}/canvas`, which runs the publishing code. Marks that only the editor needs are kept in `CHROME` in `src/canvas/frame.ts`. `e2e/tests/canvas-parity.e2e.ts` publishes every starter and compares each element's box, colors and font with the canvas at 390, 768 and 1280 px; more than 1 px apart fails. `e2e/tests/dark.e2e.ts` turns on dark mode in every starter and with every ready-made section and fails where text is hard to read. Words and icons in the accent take `--site-link`, which is worked out to be readable.

The tools at a block are `src/canvas/hands.ts` (`assets/hands.js`), loaded into the sandbox once a page is drawn. They decide nothing that needs the server: they ask with a `gesso:act` message, and `src/layers/act.tsx` (`assets/act.js`) in the editor does it: one more, move, remove, paste, a picture. `host().act` is the same door for the panels. What a copy keeps is decided once, in `src/layers/repeat.ts` and its twin `gesso_core::repeat`, both tested with `repeat.cases.json`.

What only Build has is loaded only there, with the design permission: `src/canvas/craft.ts` (`assets/craft.js`) in the sandbox for the frame around several blocks, handles, snapping and rulers, and `src/canvas/Bench.tsx` (`assets/bench.js`) for the strip below the page. Every action is one entry in `src/actions/list.ts`, with its name, its key and when it fits. The menu of a block, the search and the sheet of keys all read that list, and `src/canvas/keys.ts` decides which keys the canvas takes from a field, the page or the layers. `state.also` holds the blocks selected besides `state.selection`.

Rich text on the canvas goes through `richNodes` in `src/canvas/rich.ts`, which reads `richtext.json` and gives it the form `richtext.rs` publishes, in the look of `richtext.css`. Both sides are checked against the `published` cases in `crates/gesso-render/tests/canvas_cases.json`. Embeds in blocks and in rich text share one card. Text with blocks (`BLOCKS`) is edited in the writing editor, not in place.

### Saving edits

`store.apply` changes the document at once and hands the patch to the save queue of that page. The queue joins patches, writes itself to `localStorage` (`gesso:q:<page>:<client>`), and sends one batch after a pause of 500 ms or when a gesture ends. The canvas frame reports every keystroke at once (`gesso:edit`), so only the network waits for the pause, never the journal. A batch leaves the queue only when the server acknowledged it. Network errors, 408, 429 and 5xx are sent again with the same batch id; only a refusal or a conflict stops the queue, and then the user decides. Each save names the user who made it, and the server answers `other_account` when somebody else is signed in by then. **Keep mine** covers the fields the server named (`accept`); an edit to anything else is still compared. An edit made before the page on screen is up to date keeps its old base, so it can conflict but not overwrite silently. A tab holds a Web Lock named after its client id, so the next tab can tell which journals were left behind and send them.

The server's copy is never put on screen during a drag, or over text under the cursor. `pull` notes that the page is behind instead, and whatever stood in the way calls `catchUp` when it ends.

Code that writes to the open page in another way (AI keep, version restore) goes through `host.enqueuePersist`, which runs it after waiting edits and passes the revision to send. Code that only needs the saved draft (publish, preview, comments) awaits `host.flushPersist`.

## Data model

IDs are ULIDs stored as text. A page layout is a JSON tree of nodes (`section`, `container`, `heading`, `text`, `image`, `button`, `link`, `collection-list`). Collection items store field values in JSON, checked against `fields`: loosely in a draft, fully when it is published. Every canvas edit is a **change** (a patch). A **version** is a named snapshot. AI writes `source = ai`, `status = proposed` until keep/undo.

Each draft has a `revision` that a trigger raises on every write, whatever code made it. `edits` keeps the last 500 writes per page or item: who, which editor tab, the batch id, and which fields changed. A save names the revision it was made on. `changes::save` checks and writes in one transaction: it moves the patch past writes by others that touch other fields, or stops with a conflict. A batch id is applied once, so a retry after a lost reply is safe. Code that changes a tree outside this path must use `pages::update_by` or `items::update_by` inside `begin_immediate`, with the draft read in that same transaction.

`publish::seen` holds the one rule for what goes online. A person publishes what they were shown: `checks` gives a token for each draft, and `Shown::admit` compares it with the draft inside the transaction that publishes. Without a token it lets through only what has nothing to tell. Putting a snapshot online needs the `Cleared` that it returns, so no route can leave the question out. `pending` notes in `text_authors` who wrote each text of a draft, by a mark of the text itself. Whatever brings a text back finds its authors there, and so does a copy of a block, by one mark of everything the block says (`$words`). A plan (`schedules`) keeps the snapshot it was made for, with its authors, whatever happens to the draft later; `older_plan` in `standing` says that the two differ. `menus::follow_in` keeps the menu in step with addresses of drafts. `days` keeps apart which imported dates are whole days.

An item is edited, published, scheduled, reviewed and versioned like a page. To the change format it is a tree of one node whose properties are its fields, plus `$slug` and `$seo.…`. `items` holds the draft beside a copy of the live version; `status` is worked out from that copy. A page with `page_kind = 'item_template'` lays out the items of one collection. It is edited and published like a page but has no address, and lists of pages leave it out.

All addresses of a site go through `gesso_db::addresses`: pages, items (`{route}/{slug}`), old addresses and reserved names. `redirects` maps an old address to a page, an item or the feed of a collection, so it follows later renames. What is in the trash keeps its rows, but they lead nowhere and are in nobody's way.

Users have a unique `name`, an optional unique `email` (password sign-in), and a display name. Secrets (session tokens, invite tokens, recovery keys, WebAuthn challenges) are stored as SHA-256 only. A session ends at its longest time or when unused; its last use is written at most every 1 to 10 minutes. While an identity provider is required, `sso::keep_a_way_in` refuses, inside the same transaction, every change that would leave no owner with a password or passkey that still works. Media rows are keyed by content hash. Saved credentials (mail, Turnstile, webhooks, deploy, AI) and the addresses of webhooks and build hooks are sealed by `secretbox`.

An approval stores a hash of the draft it was given for. Publishing compares it with the current draft, so no code path has to remember to invalidate it.

## Who gets in where

`auth/doors.rs` has a line for every address of the editor: its method, who may come in (`Any`, `May(permission)`, `Owner`) and what of the site it is about (`Anywhere`, `Whole`, one page or item, a collection, a review, a suggestion, or `Asks`, where the handler takes `Part` and leaves out or refuses the rest). The guard looks there before the handler runs. An address without a line refuses everybody with a role of the site's own.

`auth/doors/table.txt` shows every address against every role, inside and outside of somebody's part. A test makes it from the router and fails when an address has no line, or when the table says something else; `GESSO_WRITE_TABLE=1 cargo test -p gesso-server --lib doors::` writes it again, and the difference is for review. Three more tests go to every address as somebody with a part of the site and look for anything from outside in answers, and for changes there. `gesso_db::own_roles::Within` turns a reach into the conditions that lists put into their SQL.

## Requests

| Who | Path | Role |
| --- | --- | --- |
| visitor | static files at `/` from the managed public directory | no editor logic |
| visitor | `/api/v1/…`, `/graphql` | read-only published content |
| visitor | `/forms/{id}`, `POST /metrics/{site}` | public, origin-checked |
| AI app | `POST /mcp` | bearer token of a connection; cookies are ignored |
| AI app | `/oauth/authorize`, `/oauth/token`, `/oauth/revoke`, `/.well-known/oauth-…` | public; codes and tokens for `/mcp` |
| operator | `GET /metrics` | owner, loopback without forwarded-client headers, or `GESSO_METRICS_TOKEN` |
| visitor | `/media/{name}` | cacheable files |
| guest | `/_preview/{secret}/…` | a draft, for whoever has the link; writes origin-checked |
| editor | `/editor` | embedded UI |
| editor | `/api/editor/…`, `/api/auth/…` | session; writes CSRF-protected |

`/editor/` and `/api/` stay on the process. The public site is the files in `--public-dir` (default `{data_dir}/public`). You can still export a folder with `gesso publish --out` or download a zip from the editor.

## Security baseline

Editor CSP with no `unsafe-inline` (canvas hashes only), a CSP per published site worked out from its content, CSRF on editor mutations, origin checks, per-IP rate limits, login lockout, AI egress allowlist, upload sniffing and re-encoding, SVG sanitization, encrypted saved secrets, named permissions, optional approval before publishing, audit log. Import does not fetch remote URLs. How releases are built and signed is in [RELEASING.md](RELEASING.md). See [SECURITY.md](../SECURITY.md).
