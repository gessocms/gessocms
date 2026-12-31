# Gesso and other systems, measured on 31 December 2026

Twelve setups with the same 500 posts, one after the other on one computer. Each had
two processor cores and 2 GB of memory. How it was done, what is the same for all
and what these numbers do not say is in [bench/](../../bench/README.md). The files
that the run wrote are in [2026-12-31/](2026-12-31/), with every single round.

**The computer:** Apple M5, 10 cores, 24 GiB, macOS (Darwin 25.6.0). All systems ran
in Docker 29.2.1, which on a Mac is a virtual machine with Linux (6.12.68, arm64, 10
cores, 8 GB). **A server with Linux will give other numbers.**

**The numbers:** the median of three rounds, and in brackets the least and the most.
Every round measured all systems, in another order. They were three runs of one round
each, right after one another in the same night, and each began with a new, empty system.
No answer failed. Other work on the computer took 7 to 22 % of all cores while nobody
asked for anything. Before each measurement the script waited until it was quiet.

**With 10,000 posts** the same was measured right afterwards: [the results](2026-12-31-10000/README.md).

**This is the Gesso that ships:** built with the settings of the `Dockerfile`, 40 MB,
in a container with nothing else. It was compiled before the last pull requests were
merged, so its own commit is not public. The code of the program is that of `b0845eeb`.

**What changed for Gesso since 26 December:** a new title is online after 25 ms and not
after 40, and one post is sent 112,000 times a second and not 26,000. The first program
was not built as it ships. [The page of that day](2026-12-26/README.md) says what else was
different, and which mistakes in our scripts we have repaired since.

## Where others do better

- **Most pages per second:** nginx with finished files. The sites made by Astro and Zola
  answered at least 179,000 and 176,000 times a second, WordPress with a page cache at least
  135,000 times. Gesso answered 112,000 times. For the other three, the program that asks
  was close to its own limit. For 1,000 pages they took 9 to 11 ms of processor
  time, and Gesso 17.
- **Memory:** nginx with the pages of Astro or Zola holds 3.8 MiB, and Gesso 13.8 MiB.
- **A change is on the website:** EmDash after 16 ms, Ghost after 24 ms, Gesso after 25 ms.
  A new post: EmDash after 12 ms, Gesso after 23 ms.
- **A change is in the content API:** Gesso is last with 26 ms. Payload needs 8 ms,
  Strapi and Directus 9, Ghost 16 and WordPress 23 to 25.
- **Size of a page:** the small templates for Astro and Zola send 3 KiB with all files,
  and the starter of Gesso 9 KiB.
- **The screen to change a post:** Payload opens it in 0.27 s over a line of 40 ms and
  20 Mbit/s, and Gesso in 0.56 s. Payload shows the text in a plain field.

## Where Gesso does better

- **The content API:** 47,000 answers a second for one post. Payload gave 3,000,
  Strapi 2,790, Ghost 1,310, Directus 1,080 and WordPress 280. Gesso and Directus
  keep answers, and the others work them out each time.
- **Memory among the systems with an editor in the browser:** 13.8 MiB with nobody
  there and 21 MiB after the load. EmDash holds 55 and 194 MiB, and the others
  between 82 and 564 MiB with nobody there. For WordPress and Ghost, most of that is MySQL,
  which reserves memory for larger sites if nobody tells it to take less.
  With MariaDB, as it comes, WordPress holds 161 MiB and not 490.
- **Pages, without nginx and a page cache:** 112,000 a second. EmDash gave 17,000, for
  smaller pages, Ghost 252 and WordPress 106. Gesso sends finished pages and EmDash
  keeps pages it has made. Ghost and WordPress make each page anew, so this mostly
  shows what a cache does, and not how fast a program is.
- **A change is on the website, among the setups of WordPress:** they need 38 to 51 ms, and
  Gesso 25.
- **The screen to change a post, over that line:** 0.56 s the first time. Strapi needs 1.9 s,
  Ghost 2.2, WordPress 2.9, EmDash 3.1 and Directus 4.8. These screens are not alike:
  Payload and Directus show the text in a plain field, and Strapi in one for Markdown.

## All numbers

| System | Version | Setup |
| --- | --- | --- |
| Astro, static | 7.5.3, Node 24.24.0, nginx 1.30.9 | Static generator. The same small template as for EmDash, as it comes without one. Nobody can edit in a browser. |
| Directus | 12.8.0, PostgreSQL 17.12, Redis 7.4.12 | Content API only. Cache in Redis that empties itself after a change, as in its deployment guide. |
| EmDash | 1.8.0, Astro 7.5.3, Node 24.24.0, SQLite | On Node, not on Cloudflare. Small pages of our own with the same style as the static site. Its cache of finished pages is on. |
| Gesso | the code of [`b0845eeb`](https://github.com/gessocms/gessocms/commit/b0845eeb), SHA-256 `fff23c71…091f4c` | A program built before (release, as the Dockerfile builds it, compiled on Darwin), in a container with nothing else. Starter "Blog", served by Gesso itself. |
| Ghost | 6.85.0, MySQL 8.4.13 | Theme that comes with it, no server in front. Its documentation puts Caddy in front for https, which does not cache. |
| Payload | 3.97.0, Next.js 16.5.3, Node 24.24.0, PostgreSQL 17.12 | Content API only, with the address of the post indexed. Its websites are Next.js apps that everybody writes for themselves. |
| Strapi | 5.68.0, Node 24.24.0, PostgreSQL 17.12 | Content API only, with the address of the post indexed. A new project with one content type, and compression on. |
| WordPress | 7.2.0, PHP 8.4, MySQL 8.4.13, nginx 1.30.9 | Theme that comes with it, no plugins, opcode cache on, 12 PHP processes. |
| WordPress with a page cache | 7.2.0, PHP 8.4, MySQL 8.4.13, nginx 1.30.9, Cache Enabler 1.8.17 | As WordPress, and nginx sends the pages the plugin has written. A change removes the page of the post and the lists. |
| WordPress with MariaDB | 7.2.0, PHP 8.4, MariaDB 10.11.18, nginx 1.30.9 | As WordPress, with the other database that it names. |
| WordPress with the cache of nginx | 7.2.0, PHP 8.4, MySQL 8.4.13, nginx 1.30.9 | As WordPress, and nginx keeps the pages. A change makes the page of the post and the list anew, with a few lines of our own. |
| Zola | 0.23.6, nginx 1.30.9 | Static generator. A small template of our own, as it comes without one. Nobody can edit in a browser. |

Settings that are not those a system comes with, or that matter here:

- **Astro, static:** nginx sends files that are compressed already (gzip_static), with one process for each core; the whole site is built again beside the old one after each change, and then switched at once; Node may use 1,280 of the 1,536 MB of the container that builds.
- **Directus:** CACHE_ENABLED, CACHE_AUTO_PURGE and CACHE_STORE=redis, as its deployment guide says; PRESSURE_LIMITER_ENABLED=false, or it answers 503 as soon as its process is busy; one process as it comes, PostgreSQL and Redis with the settings they come with; the address of a post is unique, so the database has an index for it.
- **EmDash:** its cache of finished pages is on (memoryCache), and empties itself after a change; production build, one Node process as it comes, SQLite with the settings it comes with.
- **Gesso:** limits on requests from one address are off (GESSO_*RATE_LIMIT_*), as all come from one here; everything else as it comes: finished pages in files, every save on the drive before the answer (synchronous=FULL).
- **Ghost:** NODE_ENV=production, which its image sets, one process as it comes; MySQL 8 with the settings it comes with, the only database it supports for production; no server in front: its documentation puts Caddy or nginx there for https, without a cache; limits on sign-ins do not matter here, and each request writes no line (logging__level=error).
- **Payload:** production build of Next.js, one process as it comes, PostgreSQL with the settings it comes with; slug and date have an index, and a post is asked for with pagination=false, which counts nothing; it has no cache for answers of its API.
- **Strapi:** production build, one process as it comes, PostgreSQL with the settings it comes with; strapi::compression is on, which a new project leaves to the server in front; slug has an index, and a post is asked for with withCount=false, which counts nothing; it has no cache for answers of its API without a plugin.
- **WordPress:** opcache with the settings that the image of WordPress recommends (opcache-recommended.ini); PHP-FPM with 12 processes instead of 5, behind nginx with one process for each core and gzip; the database with the settings it comes with; no page cache and no object cache: WordPress has neither without a plugin. See the setups with a cache.
- **WordPress with a page cache:** opcache with the settings that the image of WordPress recommends (opcache-recommended.ini); PHP-FPM with 12 processes instead of 5, behind nginx with one process for each core and gzip; the database with the settings it comes with; Cache Enabler writes finished pages, compressed too, and nginx sends them without PHP; 384 MB of the 2 GB for nginx and 896 for PHP, and not 128 and 1,152: the kernel keeps the files of the cache; a change removes the page of the post and the lists (its own setting).
- **WordPress with MariaDB:** opcache with the settings that the image of WordPress recommends (opcache-recommended.ini); PHP-FPM with 12 processes instead of 5, behind nginx with one process for each core and gzip; the database with the settings it comes with; no page cache and no object cache: WordPress has neither without a plugin. See the setups with a cache.
- **WordPress with the cache of nginx:** opcache with the settings that the image of WordPress recommends (opcache-recommended.ini); PHP-FPM with 12 processes instead of 5, behind nginx with one process for each core and gzip; the database with the settings it comes with; fastcgi_cache of nginx, as the documentation of WordPress shows it, for an hour; our refresh.php tells it about a change, as the plugin Nginx Helper would; 384 MB of the 2 GB for nginx and 896 for PHP, and not 128 and 1,152: the kernel keeps the files of the cache; an old page goes out while a new one is made (fastcgi_cache_use_stale updating, fastcgi_cache_background_update).
- **Zola:** nginx sends files that are compressed already (gzip_static), with one process for each core; the whole site is built again beside the old one after each change, and then switched at once.

### At rest, and starting

|  | Memory, nobody there | Memory after the load | Processor, nobody there | Start |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 3.8 MiB | 4.1 MiB (4–4.1) | 0 % | 205 ms (153–293) |
| Directus | 219 MiB (218–220) | 312 MiB (287–365) | 2.03 % (1.82–2.47) | 2,778 ms (2,626–3,475) |
| EmDash | 55.1 MiB (53.8–56.6) | 194 MiB (186–195) | 0.07 % (0.05–0.12) | 342 ms (321–648) |
| Gesso | 13.8 MiB (13.7–13.9) | 20.8 MiB (20.6–23.8) | 0.09 % (0.06–0.09) | 140 ms (118–275) |
| Ghost | 564 MiB (563–566) | 693 MiB (691–695) | 0.45 % (0.45–0.49) | 2,377 ms (2,219–2,737) |
| Payload | 82.4 MiB (78.4–82.8) | 320 MiB (320–322) | 0.27 % (0.25–0.29) | 1,710 ms (1,648–2,350) |
| Strapi | 134 MiB (131–137) | 338 MiB (330–339) | 0.6 % (0.59–0.62) | 1,436 ms (1,366–1,891) |
| WordPress | 490 MiB | 586 MiB (586–587) | 0.45 % (0.37–0.45) | 1,566 ms (1,509–1,752) |
| WordPress with a page cache | 445 MiB (444–447) | 531 MiB (525–534) | 0.41 % (0.39–0.42) | 1,351 ms (1,287–1,742) |
| WordPress with MariaDB | 161 MiB (132–164) | 206 MiB (177–210) | 0.09 % (0.09–0.12) | 1,036 ms (1,010–1,718) |
| WordPress with the cache of nginx | 445 MiB (445–447) | 538 MiB (537–539) | 0.42 % (0.4–0.47) | 1,341 ms (1,311–1,822) |
| Zola | 3.8 MiB | 4.1 MiB (4–4.1) | 0 % (0–0.01) | 196 ms (142–338) |

### Each container at rest

|  | Container | Memory | Processor |
| --- | ---: | ---: | ---: |
| Astro, static | build | 0.6 MiB | 0 % |
| Astro, static | web | 3.2 MiB | 0 % |
| Directus | cache | 9.8 MiB | 0.72 % (0.5–0.77) |
| Directus | db | 30.7 MiB (30.4–30.8) | 0.31 % (0.29–0.35) |
| Directus | web | 179 MiB (178–179) | 1.01 % (0.97–1.4) |
| Ghost | db | 450 MiB (449–454) | 0.41 % (0.39–0.44) |
| Ghost | web | 113 MiB (112–113) | 0.05 % (0.04–0.06) |
| Payload | db | 22.4 MiB (22.4–22.6) | 0.24 % (0.23–0.27) |
| Payload | web | 60 MiB (55.8–60.4) | 0.03 % (0.02–0.03) |
| Strapi | db | 31 MiB (30.9–31.1) | 0.36 % (0.36–0.38) |
| Strapi | web | 103 MiB (100–106) | 0.24 % (0.23–0.24) |
| WordPress | db | 440 MiB | 0.44 % (0.37–0.44) |
| WordPress | php | 46.6 MiB (46.5–46.6) | 0.01 % |
| WordPress | web | 3.3 MiB (3.2–3.3) | 0 % |
| WordPress with a page cache | db | 425 MiB | 0.4 % (0.38–0.41) |
| WordPress with a page cache | php | 16.4 MiB (16.4–18.4) | 0.01 % |
| WordPress with a page cache | web | 3.3 MiB | 0 % |
| WordPress with MariaDB | db | 113 MiB (83.8–114) | 0.09 % (0.09–0.11) |
| WordPress with MariaDB | php | 44.6 MiB (44.6–46.6) | 0.01 % |
| WordPress with MariaDB | web | 3.3 MiB (3.2–3.3) | 0 % |
| WordPress with the cache of nginx | db | 425 MiB (425–427) | 0.4 % (0.39–0.44) |
| WordPress with the cache of nginx | php | 16.4 MiB | 0.01 % |
| WordPress with the cache of nginx | web | 3.9 MiB | 0.01 % (0.01–0.02) |
| Zola | build | 0.6 MiB | 0 % (0–0.01) |
| Zola | web | 3.2 MiB | 0 % |

### A new post, and a change, on the website

From sending it to the system until a visitor gets it. "Answer" is when the system said that it is done.

|  | New post: at its address | and in the list | answer | New title: at its address | answer |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 894 ms (866–993) | 895 ms (867–994) | 891 ms (864–991) | 931 ms (876–1,167) | 929 ms (875–1,161) |
| EmDash | 12 ms (8–38) | 16 ms (12–42) | 8 ms (6–36) | 16 ms (12–67) | 13 ms (10–59) |
| Gesso | 23 ms (20–38) | 24 ms (20–39) | 22 ms (18–35) | 25 ms (20–63) | 24 ms (18–61) |
| Ghost | 28 ms (23–457) | 40 ms (33–469) | 20 ms (17–448) | 24 ms (18–79) | 16 ms (12–59) |
| WordPress | 41 ms (38–67) | 71 ms (66–98) | 20 ms (17–30) | 40 ms (35–78) | 18 ms (16–47) |
| WordPress with a page cache | 46 ms (44–55) | 80 ms (78–93) | 21 ms (19–28) | 51 ms (42–126) | 24 ms (18–90) |
| WordPress with MariaDB | 39 ms (36–57) | 70 ms (65–88) | 17 ms (14–35) | 38 ms (35–114) | 16 ms (14–83) |
| WordPress with the cache of nginx | 40 ms (38–54) | 75 ms (70–93) | 20 ms (18–29) | 45 ms (39–95) | 17 ms (15–57) |
| Zola | 121 ms (115–144) | 122 ms (116–145) | 120 ms (114–142) | 126 ms (119–203) | 124 ms (117–196) |

Not in this table: Directus (it has no website of its own), Payload (it has no website of its own), Strapi (it has no website of its own).

### A new post, and a change, in the content API

From sending it to the system until a visitor gets it. "Answer" is when the system said that it is done.

|  | New post: at its address | and in the list | answer | New title: at its address | answer |
| --- | ---: | ---: | ---: | ---: | ---: |
| Directus | 7 ms (5–12) | 11 ms (8–16) | 4 ms (3–7) | 9 ms (7–44) | 6 ms (5–34) |
| Gesso | 21 ms (19–30) | 24 ms (21–32) | 19 ms (17–28) | 26 ms (18–37) | 21 ms (16–34) |
| Ghost | 20 ms (18–39) | 25 ms (22–43) | 18 ms (16–35) | 16 ms (14–31) | 13 ms (11–27) |
| Payload | 6 ms (4–24) | 9 ms (6–30) | 4 ms (3–19) | 8 ms (6–67) | 6 ms (5–61) |
| Strapi | 7 ms (6–19) | 10 ms (9–23) | 6 ms (4–12) | 9 ms (7–35) | 7 ms (5–31) |
| WordPress | 27 ms (25–32) | 44 ms (42–49) | 18 ms (16–23) | 25 ms (24–37) | 16 ms (15–27) |
| WordPress with MariaDB | 23 ms (21–27) | 40 ms (38–43) | 14 ms (13–18) | 23 ms (22–28) | 14 ms (13–18) |

Not in this table: Astro, static (it has no content API), EmDash (its content API asks for a key), WordPress with a page cache (its cache keeps pages and no answers of the API: see WordPress), WordPress with the cache of nginx (its cache keeps pages and no answers of the API: see WordPress), Zola (it has no content API).

### A post on the website

|  | Size, sent | Answers per second at most | while a title changes every second | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 3.54 KiB, 1.78 KiB | at least 179,320 (177,741–181,971) | 144,113 (141,366–149,587) | 1.45 (1.32–1.54), 2.98 (2.35–3.03), 3.94 (2.88–12.8) | 1.6 (1.05–1.63), 2 (2–2.35), 3.15 (3.13–3.44) | 1.29 (1.29–1.35), 2.66 (2.59–2.76), 3.47 (3.2–3.57) |
| EmDash | 3.9 KiB, 3.9 KiB | 17,486 (17,459–17,602) | 16,933 (16,246–17,140) | 1.91 (1.85–1.97), 3.48 (2.9–3.63), 4.95 (3.95–5.61) | 1.64 (1.43–1.89), 3.42 (3.4–3.87), 7.61 (6.83–8.84) | 2.15 (1.97–2.19), 5.51 (4.59–5.6), 13.9 (7.97–15.6) |
| Gesso | 15.2 KiB, 5.22 KiB | 111,877 (110,926–118,383) | 117,113 (116,483–117,817) | 1.54 (1.44–1.71), 2.56 (2.51–2.58), 3.02 (2.74–3.63) | 1.69 (1.68–1.7), 3.01 (2.96–3.27), 3.9 (3.5–3.92) | 1.66 (1.59–1.79), 3.18 (2.96–3.47), 3.89 (3.6–21.7) |
| Ghost | 28.5 KiB, 7.82 KiB | 252 (252–262) | 259 (256–264) | 7.57 (7.26–7.65), 10.2 (9.89–11.2), 17.9 (17.8–22.6) | too many | too many |
| WordPress | 101 KiB, 23.3 KiB | 106 (106–107) | 103 (103–104) | 19.3 (19–19.4), 24 (22.7–25.9), 36 (33.2–36.4) | too many | too many |
| WordPress with a page cache | 101 KiB, 19.6 KiB | at least 135,520 (133,618–135,562) | at least 123,329 (122,039–125,316) | 1.5 (1.39–1.57), 2.73 (2.71–2.94), 3.84 (3.35–4.14) | 1.04 (0.92–1.48), 2.18 (2.18–2.2), 3.24 (3.05–3.28) | 1.37 (1.36–1.56), 2.84 (2.79–3.03), 3.45 (3.44–4.11) |
| WordPress with MariaDB | 101 KiB, 23.3 KiB | 106 (106–107) | 105 (105–106) | 19.2 (19.1–19.3), 24.1 (22.2–26.4), 32.3 (29–37.8) | too many | too many |
| WordPress with the cache of nginx | 101 KiB, 23.3 KiB | 6,334 (6,313–6,390) | 6,094 (6,071–6,134) | 3.23 (2.97–3.24), 4.57 (4.43–4.73), 5.05 (4.9–11.3) | 2.18 (2.06–2.35), 3.92 (3.54–4.1), 5.39 (4.45–5.47) | 1.66 (1.66–1.99), 3.23 (3.06–3.56), 4.18 (4.17–4.63) |
| Zola | 3.56 KiB, 1.79 KiB | at least 176,085 (175,319–176,635) | 218,478 (206,123–222,006) | 1.46 (1.44–1.68), 2.68 (2.46–3.01), 3.44 (2.83–3.53) | 1.01 (0.94–1.64), 2.12 (2.09–2.22), 3.25 (3.23–3.37) | 1.37 (1.29–1.39), 2.79 (2.63–2.8), 3.39 (3.31–3.51) |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 8.8 ms (8.8–8.9) | 4.7 MiB (4.5–4.7) | 4.9 % of a core (4.6–5) | 4.5 MiB |
| EmDash | 69.8 ms (69.4–70.1) | 191 MiB (180–192) | 27 % of a core (25.3–31.9) | 162 MiB (158–192) |
| Gesso | 17.4 ms (16.5–17.6) | 18.5 MiB (18.3–18.5) | 9.9 % of a core (8.8–10) | 19.5 MiB (19.4–19.7) |
| Ghost | 5,606 ms (5,377–5,715) | 664 MiB (662–667) |  |  |
| WordPress | 18,710 ms (18,706–18,716) | 585 MiB |  |  |
| WordPress with a page cache | 10.5 ms (10.3–10.6) | 539 MiB (538–541) | 5.8 % of a core (5.7–6.1) | 539 MiB (537–540) |
| WordPress with MariaDB | 18,727 ms (18,554–18,729) | 250 MiB (221–255) |  |  |
| WordPress with the cache of nginx | 316 ms (313–317) | 535 MiB (535–536) | 45.5 % of a core (45.5–48.1) | 535 MiB (534–536) |
| Zola | 9 ms (8.9–9) | 4.5 MiB (4.5–4.7) | 4.8 % of a core (4.8–5.1) | 4.5 MiB (4.3–4.5) |

Not in this table: Directus (it has no website of its own), Payload (it has no website of its own), Strapi (it has no website of its own).

### The list on the website

|  | Size, sent | Answers per second at most | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 1.9 KiB, 0.85 KiB | at least 184,347 (181,110–184,653) | 1.49 (1.38–1.53), 2.75 (2.33–2.84), 3.09 (2.47–3.34) | 1.23 (1.06–1.38), 2.32 (2–2.47), 2.95 (2.7–7.6) | 1.29 (1.28–1.43), 2.64 (2.63–2.65), 3.28 (3.21–3.53) |
| EmDash | 1.88 KiB, 1.88 KiB | 18,270 (18,088–18,774) | 2.03 (1.92–2.09), 3.41 (3.11–3.59), 4.18 (3.98–4.28) | 1.77 (1.59–1.93), 3.57 (3.52–3.69), 6.49 (4.56–20.7) | 1.88 (1.84–2.12), 4.03 (3.9–4.5), 8.02 (6.94–9.97) |
| Gesso | 12.5 KiB, 3.52 KiB | 125,295 (121,743–130,318) | 1.73 (1.54–1.73), 3.25 (2.87–3.27), 3.5 (3.18–3.87) | 1.48 (1.47–1.55), 2.93 (2.81–3.01), 3.29 (2.96–3.41) | 1.72 (1.65–1.74), 3.21 (3.04–3.36), 3.57 (3.38–4.58) |
| Ghost | 29.6 KiB, 6.08 KiB | 130 (130–132) | 9.94 (9.72–10.3), 13.9 (13–15.3), 22.7 (21.1–36.1) | too many | too many |
| WordPress | 141 KiB, 36.2 KiB | 68 (67–69) | 29.3 (29.3–29.5), 36.2 (35.8–40.5), 67.2 (52.3–70.6) | too many | too many |
| WordPress with a page cache | 141 KiB, 30.9 KiB | at least 125,784 (124,463–128,501) | 1.53 (1.43–1.57), 2.94 (2.45–3.06), 3.19 (2.71–3.41) | 1.27 (1.01–1.35), 2.41 (2.27–2.69), 3.46 (2.97–3.58) | 1.42 (1.39–1.44), 2.82 (2.78–2.9), 3.5 (3.48–3.73) |
| WordPress with MariaDB | 141 KiB, 36.2 KiB | 68 (67–70) | 29.5 (28.7–29.6), 36.6 (34.9–135), 52.8 (52.1–454) | too many | too many |
| WordPress with the cache of nginx | 141 KiB, 36.2 KiB | 4,981 (4,967–5,062) | 3.63 (3.46–3.87), 5.01 (4.94–5.37), 5.96 (5.8–6.3) | 2.3 (2.18–2.61), 3.59 (3.35–3.98), 5.21 (4.41–6.31) | 1.85 (1.81–1.97), 3.3 (3.25–3.42), 4.78 (4.68–4.86) |
| Zola | 2.17 KiB, 0.89 KiB | at least 181,475 (179,342–183,697) | 1.37 (1.21–1.58), 2.44 (2.4–2.5), 2.71 (2.69–3.58) | 1.31 (1.16–1.37), 2.55 (2.24–2.63), 3.38 (2.91–3.63) | 1.28 (1.28–1.36), 2.6 (2.49–2.63), 3.13 (3.11–3.18) |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 8.7 ms (8.6–8.8) | 5 MiB (4.7–5.1) | 4.4 % of a core (4.4–4.6) | 4.9 MiB (4.8–5) |
| EmDash | 65.5 ms (63.9–65.7) | 206 MiB (202–209) | 28.4 % of a core (25.7–32.2) | 175 MiB (168–176) |
| Gesso | 15.6 ms (15–15.6) | 18.2 MiB (18.1–18.3) | 8.5 % of a core (8.2–8.7) | 19.1 MiB (19–19.2) |
| Ghost | 10,171 ms (10,108–10,223) | 690 MiB (690–694) |  |  |
| WordPress | 29,032 ms (28,621–29,624) | 631 MiB (631–633) |  |  |
| WordPress with a page cache | 10.8 ms (10.6–11) | 532 MiB (526–536) | 5.6 % of a core (5.5–5.9) | 531 MiB (525–535) |
| WordPress with MariaDB | 29,044 ms (28,606–29,470) | 253 MiB (224–257) |  |  |
| WordPress with the cache of nginx | 402 ms (395–403) | 540 MiB (539–541) | 49.8 % of a core (46.2–52.4) | 539 MiB (539–540) |
| Zola | 8.9 ms (8.7–9) | 4.8 MiB (4.8–4.9) | 4.7 % of a core (4.6–4.7) | 4.8 MiB (4.7–4.9) |

Not in this table: Directus (it has no website of its own), Payload (it has no website of its own), Strapi (it has no website of its own).

### A post from the content API

|  | Size, sent | Answers per second at most | while a title changes every second | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Directus | 3.31 KiB, 3.31 KiB | 1,075 (1,072–1,115) | 891 (847–905) | 5.05 (3.82–5.67), 7.23 (6.31–7.93), 12.2 (11.7–12.5) | 2.79 (2.44–2.79), 5.68 (5.24–5.79), 9.3 (9.16–10.4) | too many |
| Gesso | 3.39 KiB, 1.69 KiB | 46,942 (45,355–47,235) | 43,794 (43,119–44,520) | 1.72 (1.54–1.83), 2.95 (2.69–3), 3.83 (3.62–4.46) | 1.59 (1.41–1.64), 2.91 (2.73–3.34), 3.89 (3.5–4.06) | 1.87 (1.8–2.11), 3.6 (3.52–3.81), 5.62 (4.58–7.7) |
| Ghost | 4.11 KiB, 1.98 KiB | 1,307 (1,290–1,384) | 1,333 (1,316–1,357) | 6.38 (6.14–6.41), 8.89 (8.46–9.31), 13.2 (10.3–16.2) | 2.57 (2.52–2.63), 5.6 (5.39–6.77), 21.2 (10.4–24) | too many |
| Payload | 3.52 KiB, 1.74 KiB | 3,004 (2,915–3,024) | 2,865 (2,838–2,870) | 4.22 (4.14–4.33), 7.29 (6.05–7.74), 15.5 (12.6–18.6) | 2.8 (2.63–2.94), 6.72 (6.02–7.29), 17.3 (15–20.7) | 3.37 (3.22–3.5), 16.8 (14.9–38.7), 55 (41.7–99.3) |
| Strapi | 3.51 KiB, 1.75 KiB | 2,788 (2,776–2,862) | 2,720 (2,699–2,766) | 4.28 (3.94–4.77), 7.2 (6.15–7.91), 16.4 (7.93–28.5) | 2.53 (2.52–2.65), 5.96 (5.18–6.6), 17 (14.8–27.4) | 3 (2.72–3.24), 26.5 (22.6–51.3), 57.4 (32.7–103) |
| WordPress | 5.31 KiB, 2.29 KiB | 276 (266–277) | 268 (267–269) | 9.97 (9.84–10), 11.8 (11.7–12.6), 21.1 (19.2–27.6) | too many | too many |
| WordPress with MariaDB | 5.31 KiB, 2.29 KiB | 279 (272–281) | 274 (273–278) | 9.77 (9.67–9.81), 12.5 (12.1–12.7), 20.2 (18.5–21.1) | too many | too many |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Directus | 1,172 ms (1,136–1,182) | 401 MiB (397–405) | 56.6 % of a core (56.4–57.8) | 389 MiB (303–396) |
| Gesso | 40.9 ms (40.7–42.1) | 25.1 MiB (25–25.4) | 15.8 % of a core (14.7–16.1) | 26 MiB (25.6–26.2) |
| Ghost | 1,024 ms (966–1,034) | 694 MiB (692–696) | 66.7 % of a core (65.7–70.8) | 693 MiB (689–696) |
| Payload | 507 ms (505–523) | 305 MiB (304–309) | 57.3 % of a core (54.3–58.2) | 305 MiB (305–310) |
| Strapi | 507 ms (499–511) | 328 MiB (322–330) | 55.4 % of a core (54.8–57.8) | 327 MiB (323–330) |
| WordPress | 7,233 ms (7,214–7,510) | 630 MiB (629–631) |  |  |
| WordPress with MariaDB | 7,155 ms (7,129–7,333) | 251 MiB (223–255) |  |  |

Not in this table: Astro, static (it has no content API), EmDash (its content API asks for a key), WordPress with a page cache (its cache keeps pages and no answers of the API: see WordPress), WordPress with the cache of nginx (its cache keeps pages and no answers of the API: see WordPress), Zola (it has no content API).

### The list from the content API

|  | Size, sent | Answers per second at most | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Directus | 34.8 KiB, 34.8 KiB | 862 (844–887) | 6.01 (5.96–6.37), 8.6 (8.22–8.83), 10.5 (10.4–11.6) | 2.79 (2.78–2.85), 6.85 (6.14–7.74), 24.3 (21.9–31.3) | too many |
| Gesso | 35.7 KiB, 14.3 KiB | 44,782 (42,893–45,229) | 1.68 (1.54–1.86), 2.89 (2.64–3.08), 3.53 (3.27–4.07) | 1.58 (1.41–2.03), 2.96 (2.74–3.54), 4.02 (3.74–4.34) | 1.87 (1.75–2.04), 3.46 (3.33–3.72), 9.51 (5.1–11.6) |
| Ghost | 43.2 KiB, 14.9 KiB | 515 (504–519) | 6.17 (6.17–6.33), 8.73 (7.98–11.4), 14.9 (12.2–27.5) | 50.3 (4.38–84), 132 (68.8–237), 155 (105–258) | too many |
| Payload | 35.7 KiB, 13.8 KiB | 1,583 (1,578–1,588) | 5.67 (5.54–5.67), 10.6 (9.37–11.3), 22.9 (22.5–25.2) | 3.25 (2.81–3.26), 10.6 (9.78–11.5), 20.8 (18.7–21.2) | too many |
| Strapi | 36.4 KiB, 14.1 KiB | 1,319 (1,261–1,328) | 6.54 (6.46–6.74), 9.09 (9.01–9.35), 14.7 (13.1–15.7) | 2.77 (2.66–2.85), 9.59 (8.36–14.3), 25.9 (23.9–27.1) | too many |
| WordPress | 54.9 KiB, 17.5 KiB | 126 (126–128) | 16.4 (16.2–16.7), 19.7 (19.3–20.4), 29.2 (28.9–33.9) | too many | too many |
| WordPress with MariaDB | 54.9 KiB, 17.5 KiB | 126 (126–128) | 16.5 (16.1–16.6), 19.6 (19.5–19.6), 27.2 (25.7–31.8) | too many | too many |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Directus | 1,447 ms (1,400–1,459) | 417 MiB (416–432) | 65.9 % of a core (65.1–66) | 330 MiB (328–365) |
| Gesso | 41.6 ms (41.2–43.7) | 21.9 MiB (21.9–24.8) | 15.8 % of a core (15.7–17.5) | 23 MiB (23–25.7) |
| Ghost | 2,710 ms (2,683–2,772) | 696 MiB (694–700) | 135 % of a core (125–138) | 699 MiB (699–700) |
| Payload | 1,110 ms (1,109–1,117) | 341 MiB (337–344) | 81.4 % of a core (78.7–81.4) | 322 MiB (322–323) |
| Strapi | 1,259 ms (1,249–1,300) | 343 MiB (333–346) | 80.2 % of a core (77.2–80.9) | 339 MiB (330–340) |
| WordPress | 15,778 ms (15,625–15,810) | 631 MiB (631–632) |  |  |
| WordPress with MariaDB | 15,816 ms (15,525–15,823) | 251 MiB (222–256) |  |  |

Not in this table: Astro, static (it has no content API), EmDash (its content API asks for a key), WordPress with a page cache (its cache keeps pages and no answers of the API: see WordPress), WordPress with the cache of nginx (its cache keeps pages and no answers of the API: see WordPress), Zola (it has no content API).

### In a browser (Chromium 149.0.7827.55)

|  | A post, all files | requests | asks other hosts |
| --- | ---: | ---: | ---: |
| Astro, static | 3.15 KiB | 3 | none |
| EmDash | 16 KiB | 4 | none |
| Gesso | 8.55 KiB | 2 | none |
| Ghost | 101 KiB | 10 | cdn.jsdelivr.net |
| WordPress | 446 KiB | 9 | none |
| WordPress with a page cache | 442 KiB | 9 | none |
| WordPress with MariaDB | 446 KiB | 9 | none |
| WordPress with the cache of nginx | 446 KiB | 9 | none |
| Zola | 3.15 KiB | 3 | none |

The screen to change a post, until its title and text are there to be changed:

|  | Over 40 ms and 20 Mbit/s: first time | again | On the same computer: first time | again | Loaded the first time | requests | Loaded again |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Directus | 4,794 ms (4,792–4,844) | 1,307 ms (1,293–1,324) | 439 ms (386–458) | 428 ms (427–431) | 9,691 KiB | 78 | 21.1 KiB |
| EmDash | 3,088 ms (3,059–3,098) | 305 ms (275–353) | 295 ms (285–335) | 139 ms (139–149) | 5,892 KiB | 31 | 34.4 KiB |
| Gesso | 563 ms (559–575) | 256 ms (254–296) | 117 ms (91–119) | 131 ms (115–134) | 323 KiB | 53 | 22.4 KiB |
| Ghost | 2,241 ms (2,237–2,244) | 341 ms (335–344) | 483 ms (449–532) | 150 ms (147–152) | 2,841 KiB | 126 | 13.7 KiB |
| Payload | 266 ms (250–268) | 130 ms (123–137) | 157 ms (157–164) | 70 ms (68–72) | 714 KiB | 19 | 24.6 KiB |
| Strapi | 1,867 ms (1,862–1,946) | 500 ms (495–504) | 536 ms (526–537) | 261 ms (257–265) | 2,059 KiB | 41 | 29.8 KiB |
| WordPress | 2,873 ms (2,818–2,889) | 576 ms (554–589) | 550 ms (544–568) | 530 ms (528–597) | 4,943 KiB | 158 | 126 KiB |
| WordPress with a page cache | 2,870 ms (2,857–2,874) | 556 ms (541–559) | 536 ms (534–550) | 515 ms (512–523) | 4,943 KiB | 158 | 126 KiB |
| WordPress with MariaDB | 2,872 ms (2,868–2,916) | 577 ms (565–591) | 568 ms (559–620) | 518 ms (515–521) | 4,943 KiB | 158 | 126 KiB |
| WordPress with the cache of nginx | 2,869 ms (2,835–2,876) | 554 ms (545–557) | 552 ms (548–611) | 521 ms (516–537) | 4,943 KiB | 158 | 126 KiB |

Not in this table: Astro, static (nobody can edit in a browser), Zola (nobody can edit in a browser).

Other work on the computer while nobody was there: 8.9 % (7.3–21.9) of all its cores.

## What a save costs Gesso

`scripts/save-speed.py` in a container with the same limits, Linux 6.12.68-linuxkit aarch64, 2026-12-31. Every save is on the drive before the answer comes.

|  | Median of 5 rounds |
| --- | ---: |
| save, median | 1.27 ms (1.25–1.34) |
| save, 95 % | 2.38 ms (2.33–3.57) |
| import 1000 posts | 2,428 ms (2,312–2,692) |
| first start | 307 ms (290–339) |

## Not measured

- The content API of EmDash. It has one that asks for a key.
- Lighthouse, pictures, https, a real network, several editors at once.
- One computer only, and none with Linux itself or an Intel or AMD processor.

## Do it again

```sh
cd bench
node run.mjs all --posts 500 --browser <Chromium>
node report.mjs
```

This run was made in three parts with `--rounds 1 --built --linux <gesso>`, each with the
systems in another order, and the rounds were put into one file for each system. `node bench/report.mjs
docs/benchmarks/2026-12-31` prints the tables above from the files.

The names belong to their owners, who had no part in this. If you know one of these
systems better than we do, please correct its setup.

## Older runs

- [26 December 2026](2026-12-26/README.md): nine setups, and an older Gesso.
- 27 December 2026: [the screen to change a post](2026-12-27-browser/),
  [with MariaDB](2026-12-27-mariadb/) and [the containers at rest](2026-12-27-rest/).
