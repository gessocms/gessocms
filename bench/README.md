# Benchmarks against other systems

Written so that somebody who does not trust us can repeat it. Everything is
here: the content, the setups, the load generator, the measurements.

> **State:** only the Gesso setup has been run, as a program and not in a
> container, to try the scripts. The setups of the other systems were written
> from their documentation and have **never been started**. There are no results
> yet, so do not quote any. The first person to run them will find mistakes.

These are not the numbers in [docs/BENCHMARKS.md](../docs/BENCHMARKS.md). Those watch
for changes that make Gesso slower. These compare whole systems.

## Run it

You need Docker with Compose 2.24 or newer, on Linux if the numbers should mean
something, four processor cores, 8 GB of memory, and Node 22 or newer.

```sh
cd bench
node run.mjs gesso --quick     # does the setup work? about a minute, after the build
node run.mjs gesso             # the real run, about 20 minutes
node run.mjs wordpress         # the next one, never two at a time
node report.mjs                # tables from results/
```

A run loads the images of that system from Docker Hub and packages from npm or
wordpress.org. `--keep` leaves the system running, to look at it. Otherwise its
containers and volumes are removed at the end.

Without Docker: `node run.mjs gesso --quick --binary ../target/release/gesso`. That
tries the scripts. The report leaves such runs out.

`node api.mjs --binary old=PATH --binary new=PATH` compares builds of Gesso with
each other: every question of the content API at fixed rates and as fast as it
goes, with 100, 1,000 and 10,000 posts, the builds in turns. `--writes 10` has
visitors counted meanwhile.

| Folder | System | Website | Content API |
| --- | --- | :---: | :---: |
| `gesso` | Gesso, built from this checkout | yes | yes |
| `wordpress` | WordPress, no page cache | yes | yes |
| `wordpress-cache` | The same with Cache Enabler, served by nginx | yes | |
| `ghost` | Ghost | yes | yes |
| `emdash` | EmDash on Node | yes | |
| `static` | Zola and nginx | yes | |
| `strapi` | Strapi | | yes |
| `payload` | Payload | | yes |
| `directus` | Directus | | yes |

Strapi, Payload and Directus have no website of their own. Compare them by the
API only, and do not put a page of Gesso next to an API answer of theirs. The
website keeps them in a table of their own for that reason.

## What is the same for all

- **Content.** 500 posts of about 640 made-up words, with subheadings, from a
  fixed seed (`lib/content.mjs`). No pictures: how systems treat them differs too
  much for one number. The run checks that each address really has its text.
- **Limits.** Two processor cores for the whole system, shared by its containers,
  and 2 GB of memory, split between them. The load generator has two others.
- **Versions.** Images by digest, packages by lock file. The newest ones of
  December 2026.
- **Setup.** What the documentation of each system recommends for production.
  Caches it recommends are on. Each `compose.yml` says why it is as it is. Limits
  on requests from one address are off, as all of them come from one here.

## What is measured

| | How |
| --- | --- |
| Start | From starting the stopped containers to a post with its content. Median of 5. |
| Nobody there | After a minute of rest: memory without the file cache, and processor time over one minute. All containers of the system together. |
| 50, 500 and 2,000 requests per second | Time to the complete answer, counted from when the request was due. A system that stalls cannot hide it. All 500 posts in turn. |
| Most per second | 32 connections that ask again at once. Median of 3 runs. If the generator was busy for more than 80 % of the time, the report says "more than". |
| A change is there after | From sending a new title to the API until a visitor sees it on the website, and measured again until the content API has it. Median of 10 each. |
| Size | HTML or JSON of one address, plain and as sent. Not images, styles and scripts. |

## What it does not say

- Pages look different in each system. The themes of WordPress and Ghost do more
  than the two small templates we wrote for Zola and EmDash. A smaller page is
  partly a simpler page.
- Everything is on one computer, without https and without a real network.
  A CDN in front makes most of these websites equally fast for visitors.
- 500 posts are a small site, and one computer is one computer.
- EmDash is made for Cloudflare first. On Node it is only part of the story. The
  time of a change is missing, because its owner signs in with a passkey, which
  a script cannot do.
- `static` measures a rebuild of the whole site on the same computer. Nobody can
  edit it in a browser, so it is a lower limit and not a rival.
- Speed is one reason to choose a system. Plugins, themes, people who know it
  and years of use are others, and WordPress has far more of all of them.

## Rules for results

1. Publish all systems of one run or none, with the machine, the date and the
   files in `results/`.
2. Never mix machines in one table. `report.mjs` refuses to.
3. If a system does badly, first suspect the setup. Ask somebody who knows it.
4. Say it when Gesso is not the fastest.
5. Check the terms of each system before you publish. Some licenses restrict what
   you may do with the software, and Directus and Strapi have their own.

## Know one of these systems better than we do?

Please correct its setup, with a link to the documentation that says so. A folder
has a `compose.yml` and a `system.mjs` with the addresses, how to fill it, and how
to change a title. `docker compose config` and
`bash .github/scripts/check-release.sh` try it without starting anything.
