# Benchmarks against other systems

Written so that somebody who does not trust us can repeat it. Everything is
here: the content, the setups, the load generator, the measurements.

The results are in [docs/benchmarks](../docs/benchmarks/README.md).

These are not the numbers in [docs/BENCHMARKS.md](../docs/BENCHMARKS.md). Those watch
for changes that make Gesso slower. These compare whole systems.

## Run it

You need Docker with Compose 2.24 or newer, on Linux if the numbers should mean
something, four processor cores, 8 GB of memory, and Node 22 or newer.

```sh
cd bench
node run.mjs gesso --quick --posts 20     # does the setup work? two minutes, after the build
(cd ../e2e && npm ci)                     # for the browser
node run.mjs all --browser <Chromium>     # the real run
node report.mjs                           # the tables of the last run again
```

The real run measures every system with 500 posts, and then every system with 10,000. For
each size all of them are filled first, and then there are three rounds, in which each
system starts, is left alone, is asked, and stops again before the next one. Every second
round goes backwards and another system is first each time, so that a computer that gets
warm or busy is no advantage for one of them. It takes about six hours, and nothing else should
run meanwhile (on a Mac, `caffeinate -i node run.mjs …` keeps it awake). `results/<time>/` then has a file for each system and size with every
single number, `save-speed.json`, and the tables made from them in `README.md`.

A run loads the images of the systems from Docker Hub, packages from npm and
wordpress.org, and Zola from GitHub. After that the containers find no other
computer. `--keep` leaves the systems there, to look at them. Otherwise their
containers and volumes are removed at the end.

`--posts 500` or `--posts 20,2000` takes other sizes, and `--rounds 5` measures more often.
With `--only-browser` a run opens nothing but the browser. `--only-rest` does the same for
the start and for memory and processor time with nobody there. `--beside "<command>"` runs
a command during each measurement: one that keeps other work on the computer away, says a
line when it is ready, and ends with its input.

### Without the internet

`--built` takes the images that are there already, and builds and loads none. A setup that
would load something then says what it needs and is left out: the results name it.

```sh
node program.mjs [--here]                 # the Gesso of this commit for Linux: out/gesso-linux
node offline.mjs --zola <zola-v0.23.6-….tar.gz>
node run.mjs all --built --linux out/gesso-linux --browser <Chromium> --files <folder>
```

- `program.mjs` builds Gesso with the tools and settings of the Dockerfile and the crates
  that `cargo fetch` has put on this computer. Its last step needs more than the 7.65 GB of
  memory that Docker has on many computers. With `--here` the Rust of this computer compiles,
  in the same version, and only the C and the last link happen in the container (arm64 only).
  With `--lean` 6 GB are enough, and the results say that it is not what ships.
  What it compiled stays in `out/here`, or in the Docker volumes `bench-gesso-*`, for the next time.
- `offline.mjs` builds the other images from what Docker has kept of earlier builds. A step
  that would load something fails.
- `--linux <gesso>` puts that program into the container of Gesso. The results have its
  SHA-256, its commit and how it was built.
- `--files` names a folder with `cache-enabler.1.8.17.zip`, the plugin of `wordpress-cache`.

Without Docker: `node run.mjs gesso --quick --posts 20 --binary ../target/release/gesso`. That
tries the scripts, and writes no tables.

`node api.mjs --binary old=PATH --binary new=PATH` compares builds of Gesso with
each other: every question of the content API at fixed rates and as fast as it
goes, with 100, 1,000 and 10,000 posts, the builds in turns. `--writes 10` has
visitors counted meanwhile.

| Folder | System | Website | Content API |
| --- | --- | :---: | :---: |
| `gesso` | Gesso, built from this checkout | yes | yes |
| `wordpress` | WordPress, no page cache | yes | yes |
| `wordpress-cache` | The same with Cache Enabler, served by nginx | yes | |
| `wordpress-nginx-cache` | The same with the cache of nginx, and no plugin from elsewhere | yes | |
| `wordpress-mariadb` | WordPress with MariaDB and not MySQL, both as they come | yes | yes |
| `ghost` | Ghost | yes | yes |
| `emdash` | EmDash on Node | yes | |
| `astro` | Pages that Astro writes, and nginx | yes | |
| `static` | The same with Zola | yes | |
| `strapi` | Strapi | | yes |
| `payload` | Payload | | yes |
| `directus` | Directus | | yes |

Strapi, Payload and Directus have no website of their own. Compare them by the
API only, and do not put a page of Gesso next to an API answer of theirs. The
website keeps them in a table of their own for that reason.

## What is the same for all

- **Content.** 500 and 10,000 posts of about 640 made-up words, with subheadings, from a
  fixed seed (`lib/content.mjs`). No pictures: how systems treat them differs too
  much for one number. The run checks that each address really has its text.
- **Limits.** Two processor cores for the whole system, shared by its containers,
  and 2 GB of memory, split between them. The load generator has two others.
- **Versions.** Images by digest, packages by lock file. The newest ones of
  December 2026.
- **Setup.** What the documentation of each system recommends for production.
  Caches it recommends are on. Each `compose.yml` says why it is as it is. Limits
  on requests from one address are off, as all of them come from one here. Each
  `system.mjs` names its settings, and the results have them above the tables.
- **Logs.** No system writes a line for each request. Gesso does not by itself, and
  the others would do more work than it.
- **Checks of the containers** run every 30 seconds, as the one of Gesso does.

## What is measured

| | How |
| --- | --- |
| Start | From starting the stopped containers to a post with its content. 3 in each round. Docker itself is in it: see `astro`, where only nginx starts. |
| Nobody there | After 20 seconds of rest: memory, and processor time over one minute. All containers of the system together, and each by itself. |
| Most per second | 32 connections that ask again at once, for 10 seconds. Only good answers count. If the generator was busy for more than 80 % of the time, the report says "at least". |
| 50, 500 and 2,000 requests per second | Time to the complete answer, counted from when the request was due. A system that stalls cannot hide it. All posts in turn. "Too many" is more than the system answered at most in the same round. With 10,000 posts only 500 per second. |
| What the load costs | Processor time of all containers of the system for 1,000 answers, and the most memory that a look every second found. |
| While a title changes every second | The most per second again, and once a second a post gets a new title, which empties caches. |
| A change is there | From sending a new title to the API until a visitor sees it on the website, and measured again until the content API has it. 5 in each round. |
| A new post is online | From sending a post to the API, as an editor does it, until a visitor gets it at its address with its last words, and until the list of the newest has it. 5 in each round, for the website and for the content API. When the system says that it is done is written down too. |
| Size | HTML or JSON of one address, plain and as sent. |
| In a browser | With an empty cache: all files of a page, and the time until the title and the text of a post are there to be changed. Then that screen again, with what the browser kept. In Chromium on the same computer, outside of the containers. It finds no other host, and which ones a page asks for is counted. |
| The same over a line | The screen to change a post again, with 40 ms for the way there and back and 20 Mbit/s that all connections share (`lib/wire.mjs`). |
| What a save costs | For Gesso only: `scripts/save-speed.py` in a container with the same limits. |

A system that cannot do something is not slow at it: below each table stands who is not in
it, and why. What failed in a round is listed too.

Every address is asked once before it is measured, and then for five seconds, so
that caches are full and programs are warm. The tables show the median of all
rounds, and the least and the most in brackets.

**Memory** is what the programs hold, share between them and need in the kernel.
Files that the kernel keeps in memory because there is room are not in it: systems
with a database of their own have many, and would look worse than they are. The
data also has what `docker stats` shows (`withFilesMiB`).

## What it does not say

- Pages look different in each system. The themes of WordPress and Ghost do more
  than the small templates we wrote for Astro, Zola and EmDash. A smaller page is
  partly a simpler page.
- Everything is on one computer, without https and without a real network.
  A CDN in front makes most of these websites equally fast for visitors.
- Astro has 10,000 posts to build again after each change, and Gesso, WordPress and the
  others have one. That is what a static generator is, and not a mistake in it.
- One computer is one computer.
- The line of 40 ms has HTTP/1.1 and no https on it, so that a browser opens six connections
  at most. A server in front with HTTP/2 would help those editors most that load many files.
- A save is only as quick as the drive says that it has it. Docker on a Mac writes into a
  file of the Mac, and whether that waits for the drive itself was not checked. A server
  may take longer, for every system here.
- Most of the memory of WordPress and Ghost is that of MySQL, which reserves it for
  larger sites. We leave each database as it comes. It can be told to take less, and
  `wordpress-mariadb` shows what another one does.
- EmDash is made for Cloudflare first. On Node it is only part of the story.
- Ghost, EmDash, Strapi, Payload and Directus answer in one Node process, as they
  come. It uses one of the two cores, and their databases the other. More processes
  would answer more, for more memory. Gesso, PHP and nginx use both cores.
- Gesso, EmDash, Directus and Cache Enabler give an answer again that they have
  worked out before. The others work it out each time. That is most of the
  difference between them, and "while a title changes" shows what is left of it.
- The screen of Payload comes with its fields filled in, before its scripts are there, and
  counts from then on. The others show nothing before their scripts have run.
- EmDash and Directus send plain text. A server or CDN in front would pack it.
- Docker on a Mac runs in a virtual machine. Its cores are not cores of the Mac:
  macOS decides which of its fast or slow ones they get.
- nginx cannot forget one page of its cache without another module. In
  `wordpress-nginx-cache` a few lines of ours make it ask for the changed pages again.
- `astro` and `static` measure a rebuild of the whole site on the same computer. Nobody can
  edit it in a browser, so they show what is possible and are no rivals.
- Speed is one reason to choose a system. Plugins, themes, people who know it
  and years of use are others, and WordPress has far more of all of them.

## Rules for results

1. Publish all systems of one run or none, with the machine, the date and the
   files in `results/`. Copy the folder of the run to `docs/benchmarks/`.
2. Never mix machines in one table. `report.mjs` refuses to.
3. If a system does badly, first suspect the setup. Ask somebody who knows it.
4. Say it when Gesso is not the fastest.
5. Check the terms of each system before you publish. Some licenses restrict what
   you may do with the software, and Directus and Strapi have their own. The one in
   the image of Directus 12.8.0 (MSCL-1.0-GPL) says nothing about benchmarks.

## Know one of these systems better than we do?

Please correct its setup, with a link to the documentation that says so. A folder
has a `compose.yml` and a `system.mjs` with the addresses, how to fill it, and how
to change a title. `docker compose config` and
`bash .github/scripts/check-release.sh` try it without starting anything, and
`node --test "lib/*.test.mjs"` tries the load generator, and the browser if there is one.

## Found while setting them up

Each of these made another system look worse than it is, or Gesso better:

- The load generator went on with a connection that nginx had closed, and counted
  that as a failure. It still did so when nobody had used that connection before.
- A change of the static sites included the fifth of a second that Docker takes to get into
  a container, and reading the posts from a folder of the Mac.
- The time until an editor is open was only looked at every half second after a while, and
  an empty field counted as one with its text.
- WordPress with the cache of nginx kept each page for one second only. With 1,000 posts
  hardly any was asked for twice in that time, and the cache was no help.
- The first look at an editor after a start was slower than the next, as the server had
  to load it. It is opened once before it is measured now.
- EmDash was not in the table of the editors, as people sign in with a passkey there.
  Chromium has one for tests.
- A check of the database every two seconds took processor time from everybody who
  has one, and made their starts up to two seconds longer.
- nginx started ten processes for two cores.
- A new Ghost asks its maker's server for a picture at each page, and here waited
  five seconds for it. It has pictures of its own now.
- Gesso, the other way round: with 50 requests a second it took 41 ms for a page that
  it has ready in one. The system held the end of the answer back. That was a mistake
  in Gesso and is corrected, and the results are from after that.
- EmDash ran without the cache of pages it is made for.
- Cache Enabler only keeps what somebody asked for as a page, so it was measured
  with an empty cache.
- Directus looks for a new version of itself, twice at each start. The containers find
  no other computer, and here that took five seconds each time. Those names now fail at
  once, for Directus and for WordPress, which looks up three in its admin and for its
  daily work. The run stops when a container looks up a name of the internet that its
  `compose.yml` does not have (`lib/lookups.mjs`). None of the others did. The first
  results have the start of Directus from before this.
- Payload and Strapi counted all posts to find one. Strapi also had no index for their
  addresses, and Payload had one. The first results are from before that too.
- The browser had its cache switched off, as the way we kept it from other hosts does that.
  So all systems loaded the screen to change a post anew each time, which cost those with
  large files most. `lib/browser.test.mjs` checks it now.
- The files of the databases in the memory of the kernel counted as theirs.
