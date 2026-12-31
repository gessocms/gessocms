# Benchmarks

Gesso should do much with little processor time and memory. This file is the
reproducible speed gate: how we measure, the budgets CI enforces, and the
numbers from a real run of `scripts/bench.sh`. Those numbers are not estimates.
The comparison with other systems is in [bench/](../bench/README.md), and
its results, with where others do better, are in [benchmarks/](benchmarks/README.md).

## How to run

```bash
# Fast gate (what PRs run). Custom suites + editor JS/CSS gzip budgets.
scripts/bench.sh --mode ci --out target/perf

# More samples, plus Criterion on gesso-render.
scripts/bench.sh --mode full --out target/perf

# Pieces on their own
cargo bench -p gesso-render --bench suite -- --mode ci --json-out /tmp/render.json
cargo bench -p gesso-server --bench http -- --mode ci --json-out /tmp/http.json
cargo bench -p gesso-server --bench publish -- --mode ci --json-out /tmp/publish.json
cargo bench -p gesso-server --bench search -- --mode ci --json-out /tmp/search.json
cargo bench -p gesso-render --bench render          # Criterion (full)
(cd editor && npm ci && npm run build)
bash scripts/check-editor-bundle.sh
```

`--mode ci` uses 8 warmup + 40 timed samples (publishing: 2/10, media
upload: 2/10). `--mode full` uses 20/200 (publishing: 2/50, media upload:
4/30). The
runner writes `target/perf/summary.md` and `summary.json`.

CI: `.github/workflows/perf.yml` runs `scripts/bench.sh --mode ci` on every
pull request, and `--mode full` on a weekly schedule and `workflow_dispatch`.
On a pull request the last step that joins all crates (LTO) is off, which builds
in two thirds of the time. Its numbers are for the limits, not for this page.

## What is measured

### Render (`crates/gesso-render/benches/`)

Custom harness (`suite`) plus Criterion (`render`). Fixtures:

| bench | fixture |
| --- | --- |
| `render_page_small` | ~11 nodes |
| `render_page_medium` | ~81 nodes |
| `render_page_500_nodes` | ~551 nodes (50 sections × 10 headings) |
| `render_seo_metadata` | title, description, canonical, social tags |
| `render_sitemap_100_pages` | 100-page `sitemap.xml` |
| `render_robots` | `robots.txt` |
| `render_redirect_rules_100` | 100 Netlify `_redirects` pairs |
| `render_redirect_html` | script-free HTML refresh page |
| `render_100_pages` | the HTML of 100 pages, in memory |

### HTTP / Axum / SQLite (`crates/gesso-server/benches/http.rs`)

In-process `tower::ServiceExt::oneshot` against a real Axum router and a
tempfile SQLite database (migrations applied). This includes handler time,
JSON, ETag hashing, and SQLite. It excludes TCP, TLS, and kernel socket
overhead — so it is a lower bound on wall-clock latency a remote client would
see, not a substitute for an external load test.

| bench | request |
| --- | --- |
| `http_public_page_get` | `GET /api/v1/pages/about` |
| `http_public_page_304` | same, `If-None-Match` |
| `http_public_json_items` | `GET /api/v1/collections/posts/items` |
| `http_graphql_page` | `POST /graphql` `{ page(slug: "about") { title } }` |
| `http_editor_shell` | `GET /editor/` |
| `http_editor_shell_304` | same, `If-None-Match` |
| `http_editor_page_load` | authenticated `GET /api/editor/pages/{id}` |
| `http_draft_save` | `POST .../changes` with `keep: true` |
| `http_publish` | `POST /api/editor/pages/{id}/publish` |
| `http_media_upload` | `POST /api/editor/media` (64×64 PNG) |
| `http_cold_start` | connect + migrate + seed + `app()` + first `/healthz` |
| `http_app_init` | connect + migrate + seed + `app()` |
| `http_first_healthz` | first `GET /healthz` after boot |

RSS is `VmRSS` from `/proc/self/status` after warmup.

### Publishing (`crates/gesso-server/benches/publish.rs`)

A site of 100 plain pages, and one with 5,000 published posts and 50 authors that have pages from
templates, a paged list and feeds, written to a temp dir. Each number is one update of the public
folder, from reading the database to the last file in its place.

| bench | update |
| --- | --- |
| `publish_100_pages` | the small site, built anew |
| `publish_5000_items_full` | first build |
| `publish_5000_items_one_edit` | one item published |
| `publish_5000_items_author` | an author published, with the pages that name them |
| `publish_5000_items_no_change` | nothing changed |

### Search in all texts (`crates/gesso-server/benches/search.rs`)

A site of 10,000 posts with 6.9 KB of rich text each, 68 MB in all, in a database file. Each number
is one answer with the 20 best places, read from the first post to the last. `search_all` holds the
samples of all of them together: a name that is there once, a word in every post, two words, words
with accents, a phone number, a phrase in Japanese, and a word that is nowhere.

### Editor bundle

`scripts/check-editor-bundle.sh` (wrapper around
`.github/scripts/check-editor-bundle.sh`) builds the production graph from
`editor/dist/index.html`, follows static imports, gzip -9s those bytes, and
fails if initial JS, initial CSS, or any on-demand entry exceeds its budget.

## Percentiles

Each timed body is `Instant::now()` around one call. Samples are sorted.
Percentile *p* is linear interpolation at rank `(p/100)*(n-1)`. Throughput is
`1e9 / mean_ns` (single-flight, not concurrent).

## Budgets (CI speed gate)

Budgets are p99 ceilings for GitHub-hosted runners, not promises to visitors.
They are several times the numbers below so a noisy shared runner still fails
on a real regression.

On GitHub the data of these suites is in memory (`GESSO_BENCH_DATA=/dev/shm/…`), so
they judge Gesso and not the drive of a shared runner. On the drive, runs of the same
code had a p99 for `http_publish` between 11 and 270 ms, with a median of 8 to 9 ms.
In memory it was 5.9 ms with a p99 of 6.4 ms (two runs of 200, 30 December 2026). The runner prints what its drive alone takes. How long until
a post is online is measured on the drive, by `scripts/publish-speed.py`.

An HTTP number over its budget is measured once more, because with 40 samples the p99
is nearly the slowest one. The first result is printed, and the second one counts.

| name | p99 budget |
| --- | ---: |
| `render_page_small` | 2 ms |
| `render_page_medium` | 5 ms |
| `render_page_500_nodes` | 15 ms |
| `render_seo_metadata` | 5 ms |
| `render_sitemap_100_pages` | 2 ms |
| `render_robots` | 0.5 ms |
| `render_redirect_rules_100` | 1 ms |
| `render_redirect_html` | 0.5 ms |
| `render_100_pages` | 10 ms |
| `http_public_page_get` / `_304` / JSON / editor GET | 25 ms |
| `http_graphql_page` | 40 ms |
| `http_draft_save` / `http_publish` | 80 ms |
| `http_media_upload` | 800 ms |
| `http_cold_start` / `http_app_init` | 3 s |
| `publish_100_pages` | 250 ms |
| `publish_5000_items_full` | 30 s |
| `publish_5000_items_one_edit` / `_author` | 2.5 s |
| `publish_5000_items_no_change` | 1.5 s |
| `search_*` | 1 s |
| process RSS | 192 MiB |
| initial JS gzip -9 | 15360 bytes |
| initial CSS gzip -9 | 20480 bytes |

On-demand budgets (each entry with the styles it links) live in
`.github/scripts/check-editor-bundle.sh`. Raise a budget in the same PR that
needs the bytes, and say why.

## Measured numbers

Run of `scripts/bench.sh --mode ci` on 27 December 2026 with commit 2bdc1f77. Nothing
else was built or tested meanwhile, but it is a laptop with programs open.

- computer: Apple M5, 10 cores, 24 GiB, `Darwin 25.6.0 arm64`
- rustc: `rustc 1.100.1 (20ddd0171 2026-11-25)`
- generated: `2026-12-27T04:39:45Z`
- gate: **pass**

| name | n | p50 | p95 | p99 | mean | rps |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `render_page_small` | 40 | 0.014 ms | 0.015 ms | 0.016 ms | 0.014 ms | 72270 |
| `render_page_medium` | 40 | 0.085 ms | 0.088 ms | 0.089 ms | 0.086 ms | 11690 |
| `render_page_500_nodes` | 40 | 0.554 ms | 0.585 ms | 0.609 ms | 0.549 ms | 1821 |
| `render_seo_metadata` | 40 | 0.018 ms | 0.019 ms | 0.019 ms | 0.018 ms | 54063 |
| `render_sitemap_100_pages` | 40 | 0.041 ms | 0.042 ms | 0.044 ms | 0.041 ms | 24430 |
| `render_robots` | 40 | 125 ns | 208 ns | 564 ns | 158 ns | 6329114 |
| `render_redirect_rules_100` | 40 | 0.002 ms | 0.002 ms | 0.003 ms | 0.002 ms | 634115 |
| `render_redirect_html` | 40 | 83 ns | 84 ns | 109 ns | 71 ns | 14084507 |
| `render_100_pages` | 40 | 1.151 ms | 1.178 ms | 1.181 ms | 1.141 ms | 876 |
| `http_public_page_get` | 40 | 0.049 ms | 0.055 ms | 0.064 ms | 0.050 ms | 19982 |
| `http_public_page_304` | 40 | 0.048 ms | 0.050 ms | 0.052 ms | 0.047 ms | 21150 |
| `http_public_json_items` | 40 | 0.124 ms | 0.135 ms | 0.148 ms | 0.124 ms | 8076 |
| `http_graphql_page` | 40 | 0.100 ms | 0.106 ms | 0.107 ms | 0.099 ms | 10073 |
| `http_editor_shell` | 40 | 0.013 ms | 0.014 ms | 0.017 ms | 0.013 ms | 76917 |
| `http_editor_shell_304` | 40 | 0.006 ms | 0.006 ms | 0.006 ms | 0.006 ms | 159795 |
| `http_editor_page_load` | 40 | 0.138 ms | 0.167 ms | 0.740 ms | 0.164 ms | 6098 |
| `http_draft_save` | 40 | 0.720 ms | 0.764 ms | 1.964 ms | 0.772 ms | 1295 |
| `http_publish` | 40 | 6.985 ms | 7.153 ms | 7.726 ms | 6.804 ms | 147 |
| `http_media_upload` | 10 | 14.056 ms | 17.130 ms | 17.812 ms | 14.598 ms | 69 |
| `http_cold_start` | 1 | 248.500 ms | — | — | 248.500 ms | — |
| `http_app_init` | 1 | 248.459 ms | — | — | 248.459 ms | — |
| `http_first_healthz` | 1 | 0.041 ms | — | — | 0.041 ms | — |
| `publish_100_pages` | 10 | 39.288 ms | 41.572 ms | 42.036 ms | 39.240 ms | 25 |
| `publish_5000_items_full` | 1 | 1247.839 ms | — | — | 1247.839 ms | — |
| `publish_5000_items_one_edit` | 10 | 230.273 ms | 234.069 ms | 234.133 ms | 231.127 ms | 4 |
| `publish_5000_items_author` | 10 | 380.918 ms | 399.328 ms | 409.185 ms | 381.989 ms | 3 |
| `publish_5000_items_no_change` | 10 | 101.181 ms | 121.402 ms | 133.349 ms | 104.925 ms | 10 |
| `search_once` | 40 | 81.483 ms | 81.749 ms | 81.821 ms | 81.510 ms | 12 |
| `search_word` | 40 | 79.784 ms | 80.058 ms | 80.118 ms | 79.803 ms | 13 |
| `search_everywhere` | 40 | 79.020 ms | 79.322 ms | 79.381 ms | 79.054 ms | 13 |
| `search_two_words` | 40 | 80.394 ms | 80.885 ms | 81.593 ms | 80.454 ms | 12 |
| `search_accents` | 40 | 80.569 ms | 81.800 ms | 82.016 ms | 80.676 ms | 12 |
| `search_number` | 40 | 79.186 ms | 79.472 ms | 80.614 ms | 79.234 ms | 13 |
| `search_japanese` | 40 | 80.102 ms | 80.317 ms | 81.310 ms | 80.055 ms | 12 |
| `search_nothing` | 40 | 78.288 ms | 78.512 ms | 79.177 ms | 78.301 ms | 13 |
| `search_all` | 320 | 79.846 ms | 81.617 ms | 81.898 ms | 79.886 ms | 13 |

The memory of the process is only read on Linux, so this run has none. See
[Footprint](#footprint-memory-processor-time-and-size).

Editor initial gzip -9: JS **14790** / 15360 bytes; CSS **14474** / 20480 bytes.

The table that was here before came from another computer with Linux, so the two say
nothing about what became faster or slower.

Re-run with `scripts/bench.sh --mode ci` and replace this table when the
hardware or the code changes. Do not invent numbers.

## How long until a post is online

`scripts/publish-speed.py` fills the blog starter with posts through the importer and
then does what people do: a new post, a correction, taking a post offline, the publish
right after it, and a change of the menu, which is on every page. "Online" is when a
visitor gets the change on the page itself, the front page, the first page of the list
and the feed. "Files" are those whose content differs, without the compressed copies:
a deploy sends them.

```bash
scripts/publish-speed.py target/release/gesso --posts 1000,5000,20000
scripts/publish-speed.py NEW --posts 1000,5000 --budgets scripts/publish-budgets.json  # as CI does
scripts/publish-speed.py NEW --posts 20000 --budgets scripts/publish-budgets.json      # every week, and before a release
```

29 December 2026, Apple M5, 10 cores, macOS, median of 3 rounds, with other builds on the
machine (load 3 to 7). "Before" is commit 17869432, "after" is aabbedd8. A publish of a
few posts does not read the rest of the site any more: the database says what changed,
and a small database beside the folder says which pages show it.

| online, and processor time | 1,000 posts | 5,000 posts | 20,000 posts |
| --- | ---: | ---: | ---: |
| a new post, before | 55 / 85 ms | 180 / 315 ms | 784 / 1,372 ms |
| a new post, after | 43 / 46 ms | 52 / 66 ms | 99 / 93 ms |
| correct it, before | 60 / 85 ms | 229 / 367 ms | 658 / 1,196 ms |
| correct it, after | 34 / 35 ms | 43 / 48 ms | 72 / 84 ms |
| change an old post, before | 45 / 65 ms | 154 / 273 ms | 739 / 1,240 ms |
| change an old post, after | 29 / 30 ms | 43 / 52 ms | 72 / 72 ms |
| take it offline, before | 54 / 80 ms | 170 / 313 ms | 676 / 1,180 ms |
| take it offline, after | 33 / 39 ms | 44 / 52 ms | 99 / 96 ms |
| another menu, front page and list, before | 43 ms | 148 ms | 659 ms |
| another menu, front page and list, after | 54 ms | 232 ms | 1,030 ms |
| another menu, every page, before | 0.9 / 2.0 s | 4.3 / 9.5 s | 18.4 / 38.2 s |
| another menu, every page, after | 1.0 / 2.0 s | 4.6 / 10.0 s | 20.9 / 40.1 s |
| a correction while that goes on, before | 138 ms | 272 ms | 1.9 s |
| a correction while that goes on, after | 143 ms | 274 ms | 2.2 s |

The files sent are the same 5 to 8 for a post, and 26,006 for the menu with 20,000 posts.
So a change of every page is not faster: with 20,000 posts it was done after 20.9 instead
of 18.4 seconds, with 5 % more processor time. In other
rounds with 10,000 posts its first pages were online after the same time as before. These
publishes look at the whole site as well: another design or template, the settings, a new
page or another address of one, a library file that nobody uses any more, a site with
locations, and the first one after a start. A site with a search box or several languages
was on this list until [#146](https://github.com/gessocms/gessocms/pull/146). With
several languages, a new post of somebody with more than 16 pages of posts still is.

31 December 2026, a site with 500 posts, Linux in a container with two cores, 60 rounds
with both programs in turns, two runs. From the request to save until a visitor gets the
new page ([#145](https://github.com/gessocms/gessocms/pull/145)):

| | before | after |
| --- | ---: | ---: |
| another title | 58.2 and 57.6 ms | 42.6 and 44.0 ms |
| a new post | 60.7 and 60.8 ms | 46.9 and 45.7 ms |

CI measures 1,000 and 5,000 posts on every pull request (job `footprint`), and 20,000
every week and when somebody starts the workflow `perf`, as before a release. The
ceilings in `scripts/publish-budgets.json` leave room for slower computers and for four
or five files more. With 5,000 and 20,000 posts they are too low for the processor time
of a post that looks at the whole site again.

How it was before that, on 27 December 2026 on the same machine: a new post took 534 ms,
3.6 s and 12.9 s with 1,000, 5,000 and 20,000 posts and sent 22,006 files (commit
1a73c5af), and 49, 143 and 516 ms with 7 files at commit 35ab9769.

## What it costs to have a save on the drive

A save is on the drive before the answer comes, so that a power cut takes nothing
that somebody saw as saved. On macOS that needs a flush of the drive itself
(`fullfsync`), which Linux does with every `fsync` already and macOS does not.

```bash
scripts/save-speed.py NEW --versus OLD          # --json FILE keeps every round
cargo test --release -p gesso-db --lib what_a_flush_costs -- --ignored --nocapture
```

27 December 2026, Apple M5, 10 cores, macOS, APFS, median of 3 rounds. "Before" is
commit 1a73c5af, which left the last saves in the cache of the drive. "After" is
commit c020ceca.

| | before | after |
| --- | ---: | ---: |
| a save, median of 300 | 0.95 ms | 7.11 ms |
| a save, 95 % | 1.10 ms | 11.42 ms |
| an import of 1,000 posts | 1.5 s | 2.5 s |
| the first start with an empty folder | 121 ms | 1,024 ms |

The database alone, 500 writes of 20 KB, same machine and commit c020ceca: median 0.05 ms
without a flush of the drive, 4.0 ms with it.

**Linux is not measured.** There every save waits for an `fsync` that it did not wait for
before (`synchronous` is `FULL` instead of `NORMAL`), and how long that takes depends on
the drive: run both commands on the server you mean to use. The comparison in
[bench/](../bench/README.md) runs the first one in a container too, at its end.

## Footprint: memory, processor time and size

`scripts/footprint.py` starts a release binary with a site of its own, does what
people do and reports what the server process used. It needs Python and nothing
else; with `--browser` and a Chromium it also measures the editor, through Node.

```bash
cargo build --release -p gesso
scripts/footprint.py target/release/gesso                         # 3 and 1,000 posts
scripts/footprint.py NEW --versus OLD --rounds 3                  # in turns, on the same data
scripts/footprint.py NEW --sizes 5000 --steps seed,start,quiet    # some of the steps
scripts/footprint.py NEW --budgets scripts/footprint-budgets.json # as CI does
```

Processor time and memory belong to one process, so a busy machine disturbs them
less than it would a clock. `minstr`, millions of instructions and macOS only,
hardly moves at all: use it to tell a small change from noise. `±` is the
distance between the lowest and the highest run, so with one round there is none.

CI runs it on every pull request (job `footprint`). The ceilings in
`scripts/footprint-budgets.json` are mostly about twice the memory and four to six
times the processor time of a build for Linux on the laptop below. A budget that was not measured fails too.
`wakeups_per_s` is the one that finds a worker that polls: at rest the server
wakes up about four times a minute, and one look a second goes past the ceiling.
Linux counts each time a thread waits, macOS each time a core wakes up, so the
numbers of the two are not alike. With an editor open and 1,000 posts, 86f0e28e had 5.7
and 53ec89a8 5.8 a second on Linux, as one question every five seconds made threads wait
24 times. The ceiling of 2 was set on macOS, which counted 0.3 there. So Linux has one of
its own for this step, 6, with the reason beside it.

A question takes fewer steps since then: it asks the database twice and not three times,
and a connection that comes back is only looked at when something was left on it. On
macOS (Apple M5, 27 Dec 2026, 120 questions each, two runs in turns) the threads of the
program changed 14 times for each question, and 25 times before. Linux was not measured
again. The ceiling should come down once it was.

Medians of 3 runs in turns on 24 Dec 2026, on a laptop (Apple silicon, 10 cores)
that was busy with other work. "Before" is the commit before the first change.

| | before | after |
| --- | ---: | ---: |
| binary | 32.2 MB | 28.6 MB |
| at rest, 3 posts: processor time in a minute | 28 ms ±6% | 2.3 ms |
| at rest, 3 posts: wakeups in a second | 3.5 | 0.07 |
| at rest, 3 posts: memory | 8.8 MB | 8.5 MB |
| with an editor open, 3 posts: processor time in a minute | 37 ms ±6% | 9 ms |
| checks of a page, 1,000 posts | 128 ms ±15% | 63 ms ±20% |
| checks of a post, 1,000 posts | 106 ms ±11% | 61 ms ±15% |
| preview of a page, 1,000 posts | 49 ms ±15% | 38 ms ±20% |
| save a draft, 1,000 posts | 3.2 ms ±15% | 1.7 ms ±34% |
| peak with one picture of 12 megapixels, 3 posts | 250 MB | 195 MB |
| peak with four of them at once, 3 posts | 436 MB | 317 MB |

### The program for Linux

The image has a program that is linked with musl, whose allocator lets one thread in
at a time. Many threads then spend their time waiting for it. So two threads answer
requests, however many cores there are (`TOKIO_WORKER_THREADS` sets another number),
three compute a publish, and one of them writes its files.

One run of each program in turns on 26 Dec 2026, with other work on the machine:
Apple M5, Docker with 10 cores, 7.6 GB and Linux 6.12.68, arm64. "Before" is
86f0e28e, "now" is 53ec89a8. Memory is what the process has for itself (`RssAnon`).
One run says nothing about differences of a fifth.

| processor time | before | now |
| --- | ---: | ---: |
| a visitor's page, 1,000 posts | 0.76 ms | 0.04 ms |
| save a draft, 1,000 posts | 2.7 ms | 2.7 ms |
| sign in, 1,000 posts | 18 ms | 12 ms |
| a JPEG of 12 megapixels, 1,000 posts | 1,060 ms | 1,023 ms |
| publish a post that all lists show, 1,000 posts | 8,718 ms | 992 ms |
| the same, 5,000 posts | 41,568 ms | 4,912 ms |
| publish everything, 1,000 posts | 11,210 ms | 1,350 ms |
| the same, 5,000 posts | 61,110 ms | 6,700 ms |
| import 1,000 posts | 13,370 ms | 2,024 ms |
| import 5,000 posts | 72,800 ms | 17,910 ms |

| memory | before | now |
| --- | ---: | ---: |
| after the first sign-in | 8 MB | 8 MB |
| at rest, 3 / 1,000 / 5,000 posts | 10 / 14 / 17 MB | 10 / 15 / 17 MB |
| peak of a sign-in, 1,000 posts | 36 MB | 36 MB |
| peak of one picture of 12 megapixels, 1,000 posts | 130 MB | 133 MB |
| peak of four at once, 1,000 posts | 231 MB | 230 MB |
| peak of publishing everything, 1,000 / 5,000 posts | 40 / 93 MB | 31 / 85 MB |
| peak of importing 1,000 / 5,000 posts | 58 / 115 MB | 25 / 135 MB |
| two minutes after all of this, 1,000 / 5,000 posts | 22 / 41 MB | 21 / 29 MB |

Ten minutes of rest took 13 to 15 ms of processor time a minute, with 3, 1,000 and
5,000 posts. That is the look of all workers once a minute (`alarm.rs`); shorter
runs miss it and show 0. With an open editor it was 42 to 45 ms.

On macOS the numbers for memory are higher, 32 MB after the first sign-in and 38 MB
at rest with 1,000 posts: its allocator keeps what was given back.

With one core and 512 MB, the script included, everything in the table with 1,000
posts went through. The peak was 123 MB, with one picture and with four, because one
core works on one at a time.

One run with 20,000 posts, all by one author, 26,002 published pages (`lto = "thin"`,
7df6c952):

| | processor time | peak of memory |
| --- | ---: | ---: |
| import | 93.2 s | 306 MB |
| publish a post | 22.7 s | 343 MB |
| publish everything | 33.2 s | 247 MB |
| sign in | 14 ms | 45 MB |
| a visitor's page | 0.06 ms | 25 MB |

It has 19 MB at rest after a start, and 54 MB two minutes after all of this.

That start took 3.9 to 4.0 seconds: each of the 2,000 pages of the author looked at
all posts. Now the pages of such a list share its order (`own` in `resolve.rs`). It is
1.03 to 1.05 seconds in 3 starts each, and 268 instead of 368 ms with 5,000 posts
(2 rounds). Both programs wrote the same files.

On 29 December 2026, on macOS, one run of each program in turns with other builds on the
machine. "Before" is 17869432 and "now" is aabbedd8:

| | 1,000 posts | 5,000 posts | 20,000 posts |
| --- | ---: | ---: | ---: |
| start until the first answer, before | 83 ms | 464 ms | 1,613 ms |
| start until the first answer, now | 12 ms | 12 ms | 12 ms |
| processor time until all is checked, before | 258 ms | 1,236 ms | 4,531 ms |
| processor time until all is checked, now | 293 ms | 1,297 ms | 4,627 ms |
| publish a post, processor time, before | 61 ms | 328 ms | 1,034 ms |
| publish a post, processor time, now | 31 ms | 22 ms | 19 ms |
| the same, peak of memory, before | 79 MB | 172 MB | 417 MB |
| the same, peak of memory, now | 70 MB | 63 MB | 152 MB |
| publish everything, peak of memory, before | 49 MB | 132 MB | 338 MB |
| publish everything, peak of memory, now | 54 MB | 134 MB | 314 MB |

Visitors get the published files at once now, if the database says that they are of its
last state, and the look at every file follows. It costs the same as before. What a
publish of everything needs did not get less either: that is the site itself.

Requests from `ab` with 32 connections in the same machine, one run each:

| | before | 10 threads | 4 | 2, as now |
| --- | ---: | ---: | ---: | ---: |
| the home page, in a second | 765 | 21,050 | 30,450 | 42,960 |
| processor time of each | 480 µs | 359 µs | 106 µs | 42 µs |

"Before" waited about 40 ms for the second part of each page. The other three send
the page from memory (`site/held.rs`). A new list of the API came 753 times a second
with two threads and 818 times before. On macOS, where the allocator does not hold
threads up, two of them send 66,240 pages a second instead of 96,200, with 30 µs of
processor time for each instead of 77.

The program for Linux has 38,639,896 bytes, built with `lto = "thin"` because the
machine had too little memory for the last step of the release. `"fat"` makes it
smaller.

That is the one for arm64. For x86-64 it is larger: 46.4 MB on 29 December 2026, built on
GitHub with glibc and `"fat"`. Nobody had measured it before, and what makes the difference has
not been looked at yet. On Linux the ceiling is 48 MB, in `scripts/footprint-budgets.json`.

### The editor in a tab

`--browser` with Chromium headless shell 1255 on macOS, 1,000 posts, one run on
26 Dec 2026:

| | |
| --- | ---: |
| a page is open and nobody does anything: processor time in a minute | 18 to 28 ms |
| the same: pictures drawn / requests in a minute | 0 / 6 |
| in the background: pictures drawn / requests in a minute | 0 / 0 |
| more memory after 60 pages were opened | 0.1 MB |
| more memory after 600 changes (3 posts) | 0.5 MB |
| processor time for a key | 3.4 ms |
| tasks over 50 ms while typing | 0 |

600 changes are one every six seconds for an hour, but made in a row. An hour of
real work was not measured.

### The editor over a slow line

Chromium headless shell 1255 with 40 ms more for each answer and 20 Mbit/s, on an
Apple M5 with macOS, 27 Dec 2026, release build. The middle of 3 rounds at
`1a73c5af` and of 5 at `91e83f04`. The time until the words of the screen are there and
nothing grey stands for them:

| ms, somebody new / once more | `1a73c5af` | `91e83f04` |
| --- | ---: | ---: |
| a post | 2,085 / 957 | 493 / 249 |
| a page | 939 / 389 | 485 / 255 |
| the first screen | 1,520 / 685 | 471 / 270 |
| answers for a post | 123 / 39 | 46 / 11 |
| a click on Posts / Pages / Media | 649 / 98 / 214 | 228 / 81 / 99 |
| a click on Design / Settings / Home | 848 / 331 / 148 | 232 / 169 / 133 |

`e2e/tests/slow-line.e2e.ts` fails above 800 and 400 ms for a screen and 300 ms for
a click. `bench/lib/browser.mjs` looked only every half second after a while then, and
showed more. It looks every 10 ms now.

### Photos of phones

Memory of the whole program while one photo is uploaded, looked at every few
milliseconds, on the same computer and day at `91e83f04`, 3 runs. It holds 52 MiB before:

| a JPEG | kept as | peak | time |
| --- | --- | ---: | ---: |
| 4032 x 3024, 6 MB | 4032 x 3024 | 203 MiB | 1.1 s |
| 6000 x 4000, 12 MB: the largest before (one run) | 6000 x 4000 | 406 MiB | 2.4 s |
| 5712 x 4284, 12 MB | 4284 x 3213 | 312 MiB | 1.3 s |
| 8064 x 6048, 23 MB | 4032 x 3024 | 304 MiB | 1.2 s |
| 8064 x 6048 in several passes, 22 MB | 3024 x 2268 | 301 MiB | 1.2 s |

At `1a73c5af` the third was refused for its pixels. Linux was not measured, and
macOS gives freed memory back late: `memtest.rs` counts 124 and 112 MB for photos of
these two sizes while they are worked on.

### What keeps the program small

The release may have 40 MiB, or 41,943,040 bytes (`binary` in
`scripts/footprint-budgets.json`). It had 41,669,552 and
32,221,280 after these steps, on macOS with Apple silicon. On December 26, 2026 it
had 34,562,448, and 58,492,560 with `deploy/lean.toml`, for computers with less
memory. As it ships, the build for Linux was not measured. `scripts/build-needs.py`
says how much memory a build needs. A clean build took
7 minutes and 30 seconds, and 4:45 after all steps but the last, which adds a tenth
of processor time. Each step, measured one after the other. The same source built in
another folder can differ by 0.1 MB:

| | bytes less |
| --- | ---: |
| the state of the server is one pointer for handlers | 66,000 |
| the text of a JSON request is read in one place | 198,000 |
| no tables of old encodings | 165,000 |
| no second packer for archives | 149,000 |
| the starters are packed | 380,000 |
| `main` calls the library and holds nothing itself | 2,977,000 |
| what is not hot is built to be small | 5,695,000 |
| the last step of the build is for speed | -380,000 |

With site languages, the write API, teams, roles of one's own and add-ons on top,
the program had 36,361,968 bytes.

The add-ons for a business with many locations and for a brand network, and the
import of many WordPress sites at once, brought it from 36,844,736 to 40,199,232.
Since then `gesso-server` is built with `"z"` instead of `"s"`, the smallest a crate
can be, and the program has 34,280,016 bytes. That line does not make the three
parts free. Without them it would have 31,326,816, so they cost 2,953,200 bytes,
and 3,354,496 with the setting from before.

What it costs, with 1,000 posts, medians of 3 runs in turns on 26 Dec 2026, in
millions of instructions:

| | `"s"` | `"z"` | |
| --- | ---: | ---: | --- |
| a visitor's page | 1.19 | 1.22 | 1.03 times |
| a list of the API | 0.403 | 0.432 | 1.07 times |
| sign in | 187 | 194 | 1.04 times |
| open a page in the editor | 10.2 | 10.8 | 1.06 times |
| the checks of a page | 120 | 122 | 1.02 times |
| save a page | 13.5 | 13.4 | the same |
| publish a post | 17,786 | 19,003 | 1.07 times |
| publish everything | 25,820 | 26,991 | 1.05 times |
| an import | 32,043 | 33,886 | 1.06 times |
| the start, until all is checked | 1,140 | 1,248 | 1.09 times |
| pictures | | | the same |

Most peaks of memory are the same. Those from the sign-in to a saved page were
about 5 MB higher in the middle run, which is what the runs of the other differ by.

The three settings again, with real requests over the network, on 26 Dec 2026
(`target/release/gesso` of 86f0e28e, Apple M5, 10 cores, 1,000 posts, medians of 2
rounds in changing order, one other job on the machine). `3` is for speed:

| | `"z"` | `"s"` | `3` |
| --- | ---: | ---: | ---: |
| bytes, macOS | 34,462,640 | 40,463,888 | 49,876,816 |
| bytes, Linux (musl, arm64) | 38,705,432 | not built | not built |
| start | 56 ms | 54 ms | 58 ms |
| memory at rest | 38 MB | 39 MB | 38 MB |
| the home page, 32 connections: in a second | 23,250 | 28,040 | 24,990 |
| the same: 99 of 100 within | 4.5 ms | 3 ms | 4 ms |
| the same: thousand instructions each | 1,270 | 1,442 | 1,444 |
| a kept list of the API: in a second | 56,870 | 64,930 | 58,630 |
| the same: thousand instructions each | 256 | 224 | 221 |
| a new list of the API, 300 in a second: half within | 2.5 ms | 2.7 ms | 2.5 ms |
| sign in: half within | 12.7 ms | 12.3 ms | 11.5 ms |
| search in titles: half within | 3.7 ms | 3.5 ms | 3.2 ms |
| save a draft: half within | 1.34 ms | 1.20 ms | 1.19 ms |
| publish a page | 92 ms | 87 ms | 88 ms |
| publish a post that 1,000 pages show | 504 ms | 503 ms | 466 ms |

So `gesso-server` stays at `"z"`. The other settings gain 0 to 13% where they gain
at all, less than two runs of the same program differ by, and the program for Linux,
which is 4 MB larger than the one for macOS, would come close to the limit or pass it.
What a request costs depends on what it does and not on this line: a page that is
sent from memory (`site/held.rs`) takes 330 thousand instructions instead of 1,274,
and 65 µs of processor time instead of 287.

The pointer also doubles what the content API answers at most, with 1,000 posts:
from 36,019 (32,514-36,934) lists in a second to 74,101 (48,823-74,527). Cores no
longer count the same thirty pointers up and down for every request.

The rules that follow from it:

- `main.rs` stays one line. What a program waits for is generic code, and the
  compiler builds it where it is waited for: once more for `main`, although the
  library has all of it. Put it into `program.rs`.
- A new crate is built small. It gets a line in `[profile.release.package]` of
  `Cargo.toml` only if a measurement says so: build the program with and without
  the line and compare the two with `scripts/footprint.py NEW --versus OLD`. The
  instructions (`minstr`) tell more than the clock. A crate of our own always gets
  a line, because `"*"` does not mean those.
- The last step of the build joins all crates and is what makes one wide step out of
  many small ones in a loop. It follows the package of the command, whatever the
  line of a library says. So the command is a package of its own, `crates/gesso`,
  and `opt-level = 3` at the top of the profile is for it. While the command was in
  `gesso-server`, which is built small, a PNG took 1.4 to 2.5 times the instructions.
- No line for `gesso` there. Cargo then keeps the symbols in the program.
  `crates/gesso/tests/profile.rs` checks these three.
- The benches belong to `gesso-server`, so their last step is for size. Compare them
  with each other, and programs with `footprint.py`.
- What goes over every pixel belongs in `gesso-pictures`, calls to encoders of the
  `image` crate as well. A generic function is built like the crate that calls it.
- An extractor or a helper that is generic over a type does as little as possible
  itself and leaves the rest to a function that knows nothing of the type
  (`json_text` in `http/wire.rs`).
- A dependency comes with `default-features = false` and the features that are
  used. `Field::text` of a form is refused by Clippy (`clippy.toml`): it was the
  only thing that needed the tables of all old encodings.
- Files in the program are packed, unless they are already (`build.rs`).
- `panic = "abort"` would save more and is not an option. One request that fails
  would stop the server for everybody.

One of each with 1,000 posts, medians of 5 runs in turns in the night to 26 Dec 2026,
lowest and highest in brackets, on the same laptop. Other work kept it busy, so the
processor time moves a lot. The instructions, in millions, hardly do:

| | before: time | instructions | now: time | instructions |
| --- | ---: | ---: | ---: | ---: |
| a visitor's page | 0.23 ms (0.13-0.26) | 1.33 | 0.16 ms (0.11-0.24) | 1.25 |
| a list of the API | 0.09 ms (0.04-0.12) | 0.46 | 0.06 ms (0.05-0.09) | 0.41 |
| an item of the API | 0.05 ms (0.04-0.08) | 0.36 | 0.05 ms (0.03-0.05) | 0.31 |
| save a page | 2.3 ms (1.4-2.9) | 14.8 | 2.5 ms (2.3-2.8) | 14.9 |
| publish a page | 429 ms (416-484) | 1,896 | 410 ms (360-451) | 1,917 |
| publish everything | 4.0 s (3.5-4.4) | 26,143 | 4.2 s (3.9-4.4) | 26,519 |
| sign in | 15.6 ms (12.9-29.2) | 188 | 16.5 ms (13.4-21.5) | 188 |
| a JPEG of 12 megapixels | 1.26 s (1.11-1.43) | 17,089 | 1.26 s (1.09-1.35) | 17,342 |
| a PNG of 6 megapixels | 567 ms (495-717) | 8,027 | 612 ms (500-635) | 8,133 |
| a PNG of 3 megapixels that can be seen through | 450 ms (362-474) | 4,993 | 446 ms (359-489) | 5,005 |
| a PNG of a screenshot, 1 megapixel | 31 ms (25-34) | 454 | 33 ms (25-38) | 454 |
| a backup | 333 ms (296-344) | 3,982 | 323 ms (315-365) | 3,976 |

At rest both have about 35 MB of memory.

A few things do cost more. Whoever compares a later program with one from before
should not take them for something new. Each was measured in the same way:

| | instructions before | now | |
| --- | ---: | ---: | --- |
| the list of starters | 39.7 | 46.5 | 1.17 times: they are unpacked for each request |
| the preview of a starter | 46.7 | 53.4 | 1.14 times, for the same reason |
| words in all texts | 87.4 | 94.1 | 1.08 times |
| read an import before the review: 1,000 Markdown files | 1,091 | 1,171 | 1.07 times |
| the same: 60 web pages | 1,239 | 1,323 | 1.07 times |
| the same: 5,000 rows of CSV | 521 | 539 | 1.03 times |
| the same: a WordPress export with 1,000 posts | 808 | 827 | 1.02 times |

That is less than a millisecond for each of the first three, and 1 to 12 ms for an
import that is read. The import itself, which takes seconds, costs the same (1.01 times).

Programs of add-ons got quicker. Their interpreter used to be built as small as it
goes, and is small like the rest now. A program with a loop of a million turns took
223 million instructions then and 79 now, and one that reads a page and puts a line
in front of it 1.3 and 1.2 (4 runs in turns, without the 16 for the page itself).

### What grows with a site

Processor time of the server for one request, in milliseconds: medians of 3 runs
in turns on the same data, lowest and highest in brackets, on the same laptop on
24 Dec 2026. "Before" is the commit before short values, partial indexes and
pages that are read on their own. A post has 3 KB of text.

| | 1,000 posts, before | after | 10,000 posts, before | after |
| --- | ---: | ---: | ---: | ---: |
| Home | 6.3 (6.3-9.6) | 0.7 (0.7-1.1) | 65 (62-73) | 1.1 (0.9-1.3) |
| the bell | 3.1 (3.1-4.1) | 0.4 (0.4-0.5) | 29 (29-31) | 0.5 (0.5-0.9) |
| counts of all posts and pages | 2.9 (2.8-4.4) | 0.4 (0.4-0.8) | 31 (30-31) | 3.0 (2.8-3.0) |
| API filter that matches nothing | 4.7 (4.6-6.1) | 0.6 (0.6-0.6) | 49 (49-53) | 4.5 (4.1-6.1) |
| API list without a filter | 1.3 (1.3-2.2) | 1.2 (1.2-1.2) | 1.6 (1.5-1.6) | 1.7 (1.5-2.0) |
| a guest opens a page | 31 (31-43) | 1.4 (1.3-1.5) | 405 (357-420) | 1.6 (1.5-2.3) |
| preview of a page | 32 (31-43) | 1.5 (1.4-1.6) | 306 (301-427) | 1.7 (1.6-2.0) |
| checks of a page | 71 (70-96) | 9.6 (9.0-9.9) | 651 (640-849) | 24 (23-25) |
| checks of a post | 51 (51-68) | 5.0 (4.7-5.2) | 482 (475-656) | 6.6 (5.9-7.8) |
| save a title | 1.4 (1.3-2.2) | 1.3 (1.3-1.6) | 1.2 (1.2-1.5) | 1.6 (1.6-2.1) |

With 3 posts there is no difference beyond the noise. A save writes the short
values too, which is the price: up to half a millisecond. What still grows with
the posts of a collection is a filter, a list that says how many pages it has,
and the counts, all over short values. The page in "checks of a page" offers
three drafts of tags, and each of those lists the posts it has.

With a host that takes no more than some redirects, the check of a page still
reads all addresses if the site has more old addresses than that: 254 ms with
10,000 posts and as many old addresses, and 565 ms before.

While 2 or 6 addresses filter a list of 10,000 posts as fast as the default
limits let them, somebody else gets 100 of 100 lists, half of them within 3 ms,
and saving in the editor takes 3 ms or less in the median. Before, 25 to 58 of
100 were answered.

A key typed on a page of 504 blocks takes 6.2 ms (6.1-6.5) of processor time in
the browser, and took 8.9 ms (8.6-8.9) while the canvas got the whole page.

`crates/gesso-server/src/cost_tests.rs` counts the steps of SQLite for these
requests on a small and a large site, so growth fails a test on any machine.

### The content API

`node bench/api.mjs --binary old=… --binary new=…`: medians of 3 runs of 3 seconds
in turns, lowest and highest in brackets, on the same laptop on 25 Dec 2026 while
other work ran on it. The load comes from the same laptop. "Before" worked out every
answer anew, and looked at every post for each list that is sorted or filtered by
a field. "After" gives an answer again until something is stored (since 30 December
2026: until something public changes, see [below](#everyday-work-on-a-large-site)). "Lists" are 10
full posts, sorted by title.

| | 1,000 posts, before | after | 10,000 posts, before | after |
| --- | ---: | ---: | ---: | ---: |
| lists in a second, at most | 1,268 (1,200-1,301) | 46,457 (41,889-51,397) | 160 (158-172) | 44,896 (33,639-50,402) |
| 1,000 lists in a second: refused | 0 | 0 | 59% | 0 |
| the same: p50 | 1.9 ms | 0.8 ms | 3,121 ms | 0.8 ms |
| the same: p95 | 3.8 ms (2.9-10) | 1.4 ms | 5,741 ms | 1.4 ms (1.4-13) |
| the same: p99 | 10 ms (3-31) | 1.5 ms | 5,917 ms | 1.6 ms (1.5-65) |
| processor time for 1,000 lists | 1,200 ms | 60 ms | 2,937 ms, most of them refused | 83 ms |
| single posts in a second, at most | 8,057 (7,688-8,837) | 48,392 (41,681-51,721) | 8,572 (7,318-9,376) | 15,922 (15,617-18,226) |
| lists nobody asked for before, at most | 1,088 (1,079-1,117) | 1,929 (1,567-2,336) | 119 (98-128) | 344 (325-388) |

The last row is what an answer costs that is not there yet, and that still grows
with the posts of a collection. See below for what a flood of them costs. All 10,000 single posts do not fit
in the 8 MiB that are kept, so most of those are read each time. Feeds are files
and did not change (about 6,700 in a second).

On 29 December 2026 the way without a kept answer got shorter: one post costs 90 to 92
instead of 114 to 116 ms of processor time for 1,000 answers with 10,000 posts, and 101
to 104 instead of 129 to 137 with 20,000 (2 runs of 4 seconds each in turns, all posts
asked for one after the other). The answers in a second did not get more: 24,800 to
25,400 and 26,500 to 28,700 before, with the load from the same busy laptop. With 1,000
posts all of them are kept and nothing changed.

With 10 page views stored in a second (`--writes 10`) nothing is right for longer
than a tenth of a second. 1,000 lists of 10,000 posts in a second are then answered
with a p95 of 12 ms (5-13) and 547 ms of processor time for 1,000 (320-557), and
before, 54% were refused.

A flood of filters that nobody asked for before, from 64 connections and with
10,000 posts, takes up to three cores with the default of four places on this
machine, and it was one core before. One place is not for such questions. With
`--public-concurrency 2` it is one core again. Medians of 3 runs of 4 seconds:

| | before | four places | two places |
| --- | ---: | ---: | ---: |
| part of the title: in a second | 318 (306-322) | 788 (717-809) | 349 (334-353) |
| processor time for one | 3.4 ms | 3.9 ms | 3.0 ms |
| cores | 1.1 | 3.1 | 1.0 |
| not this title, sorted by it: in a second | 145 (137-149) | 385 (331-394) | 136 (131-141) |
| processor time for one | 7.3 ms | 7.9 ms | 7.4 ms |

One costs a little more when others are worked out beside it: they share the
caches of the machine, and some ran on the slower cores of the laptop. The limits
of requests for each address were off here. With them, one address gets 10 in a
second.

The memory of the server right after its start is the same (about 210 MB with
10,000 posts, 100 MB with 1,000), and what is kept adds up to 8 MiB to it. Filled
to its limit it added 5 MiB, and 47 MiB with a limit of 64: it is counted with what
the system gives out for a text, and half of it is thrown away when it is full.

While 64 connections ask for the same list of 10,000 posts as fast as they can and
somebody saves about 20 times a second, 35,121 to 37,121 lists a second are
answered, and 147 to 157 before. Meanwhile a page takes a visitor 1.0 to 1.1 ms in
the median (0.6 to 0.7 before), a save 2.5 to 2.7 ms (1.5 to 1.8) and a sign-in
14 to 17 ms (13 to 14). The limits of requests for each address were off here.

### Notes on the first table

The two rows of processor time and the wakeups "after" are from one run of ten
minutes (`--idle 600`): workers look once a minute, and 20 seconds can miss that.

A picture with much detail that is saved as PNG takes more for each pixel than a
JPEG. Four cut-outs of 4 megapixels and 11 MB each, uploaded at once, add 390 to
432 MB (409 to 467 MB while only the pixels were counted). With
`--media-memory-mib 256`, which a server with 512 MB of memory uses by itself,
they add 260 MB instead of 413 MB, as fewer are decoded side by side.

These did not change beyond the noise: a request of a visitor (0.2 ms), the list
of the API with 1,000 posts (2 ms then), sign-in (15 ms, and 19 MiB that a strong
password hash takes on purpose), publishing a post (2.5 to 2.8 s in a site of
1,000 posts, most of it the file system of macOS), an import of 1,000 posts
(4 s, peak 102 MB) and publishing that whole site (4 s, peak 66 MB). At rest,
1,000 posts take 23 to 31 MB in both. With 5,000 posts, publishing everything
peaks at 115 to 137 MB in both and falls to about 40 MB afterwards.

In the browser, an open page takes 10 to 20 ms of processor time in a minute, no
frames, 18 requests a minute, 3 in a background tab, and 1.8 MB of heap that
does not grow when 60 pages are opened one after the other. A key pressed in a
post takes 1.7 ms and there are no long tasks.

The allocator of macOS keeps large blocks for one to two minutes after a peak
before it gives them back, so "after" is only meaningful there after a wait.

## Everyday work on a large site

30 December 2026: a round of repairs for sites with thousands of posts, most of them for
a question to the database that read every post to find a few. Each row is from the
pull request it names, which has the smaller site as well, the lowest and highest round,
and what did not get faster. Median of 3 to 5 rounds with both programs in turns on the
same data, release builds, Apple M5, 10 cores, macOS. **Other work ran on the computer**,
so read these as before and after, not as what another computer needs.

20,000 posts, in the time until the answer:

| | before | after | |
| --- | ---: | ---: | --- |
| Home of the editor | 127 ms | 0.5 ms | [#93](https://github.com/gessocms/gessocms/pull/93) |
| the list of posts, last edit first | 59 ms | 7.3 ms | [#97](https://github.com/gessocms/gessocms/pull/97) |
| the posts of a list in the page editor, on opening the page | 229 ms | 7.8 ms | [#108](https://github.com/gessocms/gessocms/pull/108) |
| the same on opening the layout of a post | 474 ms | 18.6 ms | [#108](https://github.com/gessocms/gessocms/pull/108) |
| all posts as a CSV file | 5.1 s | 0.59 s | [#97](https://github.com/gessocms/gessocms/pull/97) |
| the same for the list by title | 14.5 s | 1.1 s | [#130](https://github.com/gessocms/gessocms/pull/130), one round |
| the same with the tab **live** | 6.3 s | 0.79 s | [#130](https://github.com/gessocms/gessocms/pull/130), one round |
| a program reads all posts through the write API | 9.6 s | 1.1 s | [#97](https://github.com/gessocms/gessocms/pull/97) |
| a program reads 20,005 redirects through the write API | 19.3 s | 1.2 s | [#100](https://github.com/gessocms/gessocms/pull/100) |
| the previous and the next post, near the top of the list | 63 ms | 3.2 ms | [#102](https://github.com/gessocms/gessocms/pull/102) |
| the same in a list by title | 982 ms | 89 ms | [#102](https://github.com/gessocms/gessocms/pull/102) |
| put a post first in the order by hand | 418 ms | 19 ms | [#117](https://github.com/gessocms/gessocms/pull/117), of drafts |
| the longest save of a person beside it | 411 ms | 22 ms | [#117](https://github.com/gessocms/gessocms/pull/117) |
| upload a small picture, until the answer | 377 ms | 49 ms | [#119](https://github.com/gessocms/gessocms/pull/119) |
| upload 200 of them, until the last answer | 70 s | 9.1 s | [#119](https://github.com/gessocms/gessocms/pull/119) |
| what the server does for the hints below the links of a menu | 547 ms | 0.8 ms | [#114](https://github.com/gessocms/gessocms/pull/114) |
| where a picture is used, one in one post | 459 ms | 2.7 ms | [#136](https://github.com/gessocms/gessocms/pull/136) |
| the list of unused files | 1,676 ms | 13 ms | [#136](https://github.com/gessocms/gessocms/pull/136) |
| the longest save of a person while a file is deleted | 406 ms | 22 ms | [#136](https://github.com/gessocms/gessocms/pull/136) |
| another address for one of the newest posts, each with an old address | 933 ms | 256 ms | [#137](https://github.com/gessocms/gessocms/pull/137), 3 rounds |
| correct a post, on a site with a search box | 722 ms | 51 ms | [#146](https://github.com/gessocms/gessocms/pull/146), 3 and 2 posts |
| correct an old post, on a site with several languages | 592 ms | 139 ms | [#146](https://github.com/gessocms/gessocms/pull/146), 3 posts |
| correct a new post there | 589 ms | 88 ms | [#146](https://github.com/gessocms/gessocms/pull/146), 2 posts |
| correct a translation there | 616 ms | 27 ms | [#146](https://github.com/gessocms/gessocms/pull/146), 2 posts |
| an automatic deploy to a bucket on the same computer, after two corrected posts | 26.1 s | 1.5 s | [#135](https://github.com/gessocms/gessocms/pull/135), 3 rounds |
| publish a post after a new description of a picture | 1,013 ms | 46 ms | [#95](https://github.com/gessocms/gessocms/pull/95) |
| the longest save of a person while an AI app edits 50 posts | 4.2 s | 55 ms | [#96](https://github.com/gessocms/gessocms/pull/96) |
| the report of visits, 90 days, 100,000 stored views | 3.4 s | 0.22 s | [#98](https://github.com/gessocms/gessocms/pull/98) |
| the same with 1,000,000 stored views | none after 30 s | 3.0 s | [#98](https://github.com/gessocms/gessocms/pull/98) |
| the first answer after a crash, with a saved post not online yet | 1.9 s | 0.1 s | [#105](https://github.com/gessocms/gessocms/pull/105) |
| the first answer after a start with 25 planned posts overdue | 2.1 s | 0.43 s | [#105](https://github.com/gessocms/gessocms/pull/105) |

Where the number of posts is not what counts:

| | before | after | |
| --- | ---: | ---: | --- |
| select a button on a site with 2,003 pages, line of 200 ms and 5 Mbit/s | 9.3 s | 0.50 s | [#92](https://github.com/gessocms/gessocms/pull/92) |
| open **Statistics → Google** there, the same line | 5.4 s | 0.76 s | [#99](https://github.com/gessocms/gessocms/pull/99) |
| open a page of 2,030 blocks for translating, work of the browser | 5.3 s | 0.57 s | [#107](https://github.com/gessocms/gessocms/pull/107) |
| put a backup with 10,000 files in place, macOS | 68 s | 2.7 s | [#94](https://github.com/gessocms/gessocms/pull/94) |
| the same on Linux, ext4 | 83 s | 2.0 s | [#94](https://github.com/gessocms/gessocms/pull/94) |
| a page with a film, its picture a photo of 4000 x 2250: size | 1,540 KB | 163 KB | [#90](https://github.com/gessocms/gessocms/pull/90) |
| the same: largest paint on a slow phone (400 kbit/s, 400 ms) | 31.7 s | 4.1 s | [#90](https://github.com/gessocms/gessocms/pull/90) |
| scroll a page of 1,664 blocks in the editor, phone screen, each step | 36 to 40 ms | 3 to 4 ms | [#112](https://github.com/gessocms/gessocms/pull/112) |
| the same with a processor five times slower | 170 ms | 13 to 15 ms | [#112](https://github.com/gessocms/gessocms/pull/112) |
| one webhook attempt while 5,000 deliveries wait, work of the server | 73 M instructions | 4 M | [#113](https://github.com/gessocms/gessocms/pull/113) |
| the answer to a save in an article of 50 KB, size | 51 KB | 0.7 KB | [#132](https://github.com/gessocms/gessocms/pull/132) |
| the same for a published article of 200 KB | 404 KB | 0.8 KB | [#132](https://github.com/gessocms/gessocms/pull/132) |
| the time of that save, line of 300 ms and 1 Mbit/s | 5.2 s | 2.0 s | [#132](https://github.com/gessocms/gessocms/pull/132) |

A site that counts its visits, 32 visitors at once, each with a view and three vitals that
are on the drive before the answer ([#110](https://github.com/gessocms/gessocms/pull/110),
after [#103](https://github.com/gessocms/gessocms/pull/103) had made each of them cheaper):

| | before #110 | after |
| --- | ---: | ---: |
| visits in a second, 1,000 posts | 40 | 376 |
| visits in a second, 20,000 posts | 28 | 255 |
| a save beside them, 1,000 posts | 182 ms | 29 ms |
| a save beside them, 20,000 posts | 241 ms | 32 ms |

The public API while somebody writes, 20,000 posts, processor time of the server for one
answer right after a draft was saved ([#125](https://github.com/gessocms/gessocms/pull/125)). It keeps
its answers until something public changes, and no longer until anything is stored:

| | before | after |
| --- | ---: | ---: |
| a list of 100 | 5.9 ms | 0.14 ms |
| 10 posts, sorted by title | 20.7 ms | 0.12 ms |
| one post | 0.45 ms | 0.14 ms |
| a list of 100 after something public changed | 10.3 ms | 10.9 ms |

Finished pages, on Linux with two threads that answer: 2.5 to 3.3 times as many in a second
([#106](https://github.com/gessocms/gessocms/pull/106)). nginx, sending the same files with the same
setting for the log, was 4.2 to 5.5 times ahead before and is 1.5 to 2.2 times ahead now. With
few visitors at once nobody notices a difference.

What did not change: on the screen, a list sorted by title or with the tab **live** still
reads all posts (about 80 and 50 ms), one uploaded picture costs the server as much work as
before, now after the answer, deleting a file still takes about 0.4 s, giving a post from the
middle of the blog another address still makes Gesso look at the whole site, and #110 does
nothing for one visitor at a time. With 1,000
posts the differences are smaller, and some are too small to notice. A list in the page
editor that shows every post with a picture, without a limit, takes more work than before
(1.8 times with 1,000 posts).

## Publishing a whole site

Time of the publish request, which waits for the live site to be updated. Pages
have 25 nodes each. Each size starts with a full build, followed by
edits to one page. Measured on a developer laptop (Apple silicon, macOS, APFS)
that was busy with other work, release build with LTO off.

| pages | before: full build | before: one-page edit | after: full build | after: first edit | after: next edits |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4.38 s | 4.69 to 5.02 s | 0.15 s | 0.30 s | 0.05 s |
| 5,000 | 23.2 s | 22.8 to 24.1 s | 0.78 s | 1.26 s | 0.19 to 0.25 s |

"Before" rendered every page and flushed every file to the disk one by one. On
macOS each flush waits for the drive itself, which is most of those numbers, so
expect a smaller difference on Linux. "After" renders pages whose inputs
changed, flushes the files together, and edits the previous copy of the site
in place before swapping it in. The first edit creates that copy.

A site with 300 MiB of images, same machine: the zip download starts after
11 ms and takes 0.42 s, and the process never uses more than 17 MB of memory.

### Items

`publish_5000_items_*`, `--mode ci`, on 22 Dec 2026. Same kind of machine, busy
with other work, release build with LTO off. "Before" is the first version with
item pages. The load of the machine differed between the runs: in a run beside
"before", one item took 0.58 s and one author 1.15 s, so read the table as
"about three times as fast for one item", not as exact numbers.

| update | before p50 | after p50 | after p99 |
| --- | ---: | ---: | ---: |
| full | 5.66 s | 3.48 s | 3.48 s |
| one item | 1.61 s | 0.33 s | 0.36 s |
| one author | 1.51 s | 0.74 s | 1.09 s |
| no change | 0.19 s | 0.14 s | 0.17 s |

### A site that moved here

The export of the next section, with 2,000 posts and as many old addresses that
lead to the new ones. Every old address is a file. Before 23 Dec 2026 all of
them were written again at each publish. Same laptop, release build.

| | before | after |
| --- | ---: | ---: |
| publish one post, once the server has done it before | 0.95 to 1.1 s | 0.18 s |
| the first post after a full build | 2.5 s | 0.9 s |

With 22 KB of text in each post (44 MB in all), the largest memory footprint of
a server that builds the whole site was 407 MB when it read all items at once,
and is 155 MB now that it reads them in parts.

### Search

`search_all`, 10,000 posts, `--mode ci` (320 answers), 24 Dec 2026, Apple M5, release build. The aim
is 95 of 100 answers within 200 ms.

| the machine | p50 | p95 |
| --- | ---: | ---: |
| busy with other builds (load 11 to 13) | 139 ms | 199 ms |
| a quieter moment (80 answers) | 93 ms | 107 ms |

There is no index. The posts are read one after the other and nothing is kept, so saving a post costs
what it did, and so does a server that nobody searches. Looking at 32 letters at once took the work
on one post from 16 µs to 5 µs. An index is worth its price only when these numbers do not hold; it
was not measured on Linux yet, which the weekly run of `scripts/bench.sh` does.

One answer reads at most 96 MiB, some 14,000 posts like these. On a larger site it says how far it
got, and the next one goes on from there.

## Moving a large site in

A generated WordPress export with 2,000 posts, 20 pages, 60 tags, 20
categories and 5 writers. Each post has two pictures of 1200 x 800, all
different, from a server on the same machine. Release build, same laptop, busy
with other work.

| step | time |
| --- | ---: |
| read 14 MB and show the plan | 1.3 s |
| work the plan out again after a choice | 0.02 s |
| fetch, check and resize 4,000 pictures | 2 min |
| write and publish 2,085 entries and 26 pages | under 10 s |
| take everything back | 2.6 s |

The process used at most 231 MB. The server
was killed with 1,512 pictures done and went on from there. A second export
with 3,000 posts and no pictures was killed while writing entries, while
publishing, and while taking them back; nothing was missing or there twice.
Pages of the single posts were not built in this run.
