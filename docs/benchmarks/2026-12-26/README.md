# Gesso and other systems, measured on 26 December 2026

> The newest run, of 31 December 2026, is in [the folder above](../README.md). This page
> is about the first one and stays as it was.

Nine setups with the same 500 posts, one after the other on one computer. Each had
two processor cores and 2 GB of memory. How it was done, what is the same for all
and what these numbers do not say is in [bench/](../../../bench/README.md). The files
that the run wrote are in [2026-12-26/](.), with every single round.

**The computer:** Apple M5, 10 cores, 24 GiB, macOS (Darwin 25.6.0). All systems ran
in Docker 29.2.1, which on a Mac is a virtual machine with Linux (6.12.68, arm64, 10
cores, 8 GB). It was a laptop with other work on it: while nobody asked for anything,
that took 4 to 9 % of all cores. **A server with Linux will give other numbers.**

**The numbers:** the median of three rounds, and in brackets the least and the most.
Every round measured all systems, in another order. No answer failed. Zola is in
`bench/` too, and was not tested.

**Gesso was not measured as it ships.** Docker had too little memory to build
the program with all its optimizations. This one was made without link-time
optimization and with one part of it built in 32 pieces. It is 59 MB and not below
40, and ran on Debian and not in the image that we publish. Whether the program that
ships is faster or slower was not measured.

**It is also from before a change.** Later on the same day Gesso began to send small
pages from memory and to answer with two threads, and publishing got cheaper
([BENCHMARKS.md](../../BENCHMARKS.md#the-program-for-linux)). None of that is in the
numbers here, and the comparison was not repeated with it.

**Corrected on 27 December 2026.** For the screen to change a post, the script had
switched the cache of the browser off, so that this page showed the other systems much
slower at opening it a second time than they are. The script is repaired and tested, and
Directus, Ghost, Payload, Strapi and WordPress were measured again. Gesso was not, so it is not in that table, and
nothing here says that its editor opens faster than another one.

**Also corrected on that day:** the start of Directus, which stood here as 12.7 seconds.
Ten of them were two questions for a newer version of itself to a computer that the
containers cannot find. That now fails at once, and it is 2.5 seconds. The table of 26
December has no number for it any more. How much each container holds, and WordPress
with another database, were measured on the same day too: see
[Each container at rest](#each-container-at-rest).

**The scripts have changed since.** They measure 10,000 posts too, a new post until a
visitor gets it, what the load costs, the editor over a line of 40 ms and 20 Mbit/s, and
every system in the same run with the Gesso that ships. That run is the one of 31
December, so nothing of it is on this page. [bench/](../../../bench/README.md) has the command.

## Where others do better

- **Most pages per second:** nginx with finished files. The site made by Astro
  answered at least 181,000 times a second and WordPress with a page cache at least
  139,000 times. Gesso answered 26,000 times. For those two, the program that asks
  was close to its own limit.
- **Memory:** nginx with the pages of Astro holds 3.8 MiB, and Gesso 13.3 MiB.
- **Processor time with nobody there:** nginx took none, and EmDash 0.02 % of a core.
  Gesso took 0.04 %, and WordPress with MariaDB 0.06 % on the next day.
- **A change is on the website:** EmDash after 13 ms, Ghost after 20 ms, WordPress
  after 36 ms, Gesso after 40 ms. The site made by Astro needs 955 ms, as it builds
  all pages again.
- **A change is in the content API:** Gesso is last with 38 ms. Payload needs 6 ms,
  Strapi 8, Directus 9, Ghost 15 and WordPress 24.
- **Size of a page:** the small templates for Astro and EmDash send less than the
  starter of Gesso. EmDash sends more files with it, so that all of a page is more.
- **The screen to change a post, opened again:** Payload after 36 ms and Ghost after
  146 ms. Gesso was only tried once with the cache on, in a short run that is not
  published, and was slower than both.

## Where Gesso does better

- **The content API:** 49,000 answers a second for one post. Payload gave 3,150,
  Strapi 2,790, Ghost 1,390, Directus 1,120 and WordPress 280. Gesso and Directus
  keep answers, and the others work them out each time.
- **Memory among the systems with an editor in the browser:** 13.3 MiB with nobody
  there and 28 MiB after the load. EmDash holds 54 and 192 MiB, and the others
  between 83 and 566 MiB with nobody there. For WordPress and Ghost, nine and eight
  tenths of that are MySQL, which reserves memory for larger sites if nobody tells it
  to take less. With MariaDB, as it comes, WordPress holds 162 MiB and not 491.
- **Pages, without nginx and a page cache:** 26,000 a second. EmDash gave 17,000, for
  smaller pages, Ghost 271 and WordPress 110. Gesso sends finished files and EmDash
  keeps pages it has made. Ghost and WordPress make each page anew, so this mostly
  shows what a cache does, and not how fast a program is.

At 50 requests a second, every system answered 99 of 100 within 45 ms, in every round.

## All numbers

| System | Version | Setup |
| --- | --- | --- |
| Astro, static | 7.5.3, Node 24.24.0, nginx 1.30.9 | Static generator. The same small template as for EmDash, as it comes without one. Nobody can edit in a browser. |
| Directus | 12.8.0, PostgreSQL 17.12, Redis 7.4.12 | Content API only. Cache in Redis that empties itself after a change, as in its deployment guide. |
| EmDash | 1.8.0, Astro 7.5.3, Node 24.24.0, SQLite | On Node, not on Cloudflare. Small pages of our own with the same style as the static site. Its cache of finished pages is on. |
| Gesso | e8ea6949411a72db339fdaaabcf12a773ddb0be9 | A program built before, in a container with Debian. Starter "Blog", served by Gesso itself. |
| Ghost | 6.85.0, MySQL 8.4.13 | Theme that comes with it, no server in front. Its documentation puts Caddy in front for https, which does not cache. |
| Payload | 3.97.0, Next.js 16.5.3, Node 24.24.0, PostgreSQL 17.12 | Content API only, with the address of the post indexed. Its websites are Next.js apps that everybody writes for themselves. |
| Strapi | 5.68.0, Node 24.24.0, PostgreSQL 17.12 | Content API only. A new project with one content type, and compression on. |
| WordPress | 7.2.0, PHP 8.4, MySQL 8.4.13, nginx 1.30.9 | Theme that comes with it, no plugins, opcode cache on, 12 PHP processes. |
| WordPress with a page cache | 7.2.0, PHP 8.4, MySQL 8.4.13, nginx 1.30.9, Cache Enabler 1.8.17 | As WordPress, and nginx sends the pages the plugin has written. A change removes the page of the post and the lists. |

### At rest, starting, and a change

|  | Memory, nobody there | Memory after the load | Processor, nobody there | Start | A change is on the website after | in the API after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 3.8 MiB | 3.9 MiB | 0 % | 139 ms (131–165) | 955 ms (903–1,050) |  |
| Directus | 215 MiB (213–216) | 293 MiB (292–322) | 1.35 % (1.06–1.46) | see below |  | 9 ms (7–22) |
| EmDash | 54.2 MiB (53.6–56.2) | 192 MiB (189–196) | 0.02 % (0.01–0.02) | 315 ms (303–694) | 13 ms (9–25) |  |
| Gesso | 13.3 MiB (13.2–16.4) | 28 MiB (24.9–28.8) | 0.04 % (0.04–0.05) | 158 ms (141–239) | 40 ms (37–55) | 38 ms (34–48) |
| Ghost | 566 MiB (563–566) | 700 MiB (698–723) | 0.4 % (0.38–0.42) | 2,196 ms (2,150–3,062) | 20 ms (17–52) | 15 ms (13–39) |
| Payload | 82.8 MiB (81–83.1) | 313 MiB (312–336) | 0.13 % (0.12–0.15) | 1,574 ms (1,543–1,996) |  | 6 ms (5–21) |
| Strapi | 127 MiB (127–128) | 327 MiB (322–329) | 0.29 % (0.27–0.43) | 1,284 ms (1,262–2,106) |  | 8 ms (7–26) |
| WordPress | 487 MiB (485–487) | 587 MiB (577–613) | 0.36 % (0.34–0.4) | 1,535 ms (1,482–1,800) | 36 ms (34–62) | 24 ms (22–34) |
| WordPress with a page cache | 447 MiB (445–448) | 531 MiB (515–545) | 0.35 % | 1,308 ms (1,276–1,352) | 42 ms (41–62) |  |

### Each container at rest

Measured on 27 December 2026 (UTC) on the same computer with the same versions, three
rounds, each system in another place each time. Gesso was not measured with them, and
its numbers above are of one container. WordPress with a page cache was left out, as
its setup loads a plugin from the internet. Strapi had an index for the address of a
post this time, and in the other tables it had none.

|  | Memory, nobody there | Processor, nobody there | Start |
| --- | ---: | ---: | ---: |
| Astro, static | 3.8 MiB | 0 % | 138 ms (120–168) |
| Directus | 213 MiB (213–221) | 1.34 % (1.27–1.37) | 2,470 ms (2,414–2,560) |
| EmDash | 57.5 MiB (55.2–58.4) | 0.02 % (0.01–0.02) | 294 ms (286–332) |
| Ghost | 567 MiB (566–569) | 0.37 % (0.36–0.39) | 2,140 ms (2,116–2,337) |
| Payload | 80.5 MiB (76.6–83.1) | 0.14 % (0.1–0.14) | 1,516 ms (1,487–1,536) |
| Strapi | 123 MiB (123–130) | 0.25 % (0.23–0.36) | 1,258 ms (1,232–1,290) |
| WordPress | 491 MiB | 0.34 % (0.3–0.35) | 1,492 ms (1,478–1,511) |
| WordPress with MariaDB | 162 MiB (162–163) | 0.06 % | 956 ms (941–977) |

What each container holds of that:

|  | Container | Memory | Processor |
| --- | ---: | ---: | ---: |
| Astro, static | build | 0.6 MiB | 0 % |
| Astro, static | web | 3.2 MiB | 0 % |
| Directus | cache | 9.8 MiB (9.8–10.1) | 0.79 % (0.78–0.8) |
| Directus | db | 26.7 MiB (26.6–30.4) | 0.12 % (0.11–0.19) |
| Directus | web | 176 MiB (176–180) | 0.39 % (0.37–0.43) |
| Ghost | db | 452 MiB (451–455) | 0.34 % (0.33–0.35) |
| Ghost | web | 114 MiB (114–116) | 0.03 % (0.03–0.04) |
| Payload | db | 20.3 MiB (20.2–22.3) | 0.13 % (0.1–0.13) |
| Payload | web | 60.2 MiB (56.4–60.7) | 0.01 % |
| Strapi | db | 26.6 MiB (26.3–31.1) | 0.1 % (0.1–0.21) |
| Strapi | web | 97 MiB (96.3–98.9) | 0.14 % (0.13–0.15) |
| WordPress | db | 441 MiB | 0.34 % (0.3–0.34) |
| WordPress | php | 46.6 MiB (46.5–46.6) | 0.01 % |
| WordPress | web | 3.3 MiB | 0 % |
| WordPress with MariaDB | db | 112 MiB (112–113) | 0.05 % |
| WordPress with MariaDB | php | 46.8 MiB (46.6–46.8) | 0.01 % |
| WordPress with MariaDB | web | 3.2 MiB (3.2–3.3) | 0 % |

Other work on the computer meanwhile: 4.3 % of all its cores, and in the last round up
to 23.6 % for Astro, Directus, Payload and Strapi. The files are in
[2026-12-27-rest/](../2026-12-27-rest/).

### A post on the website

|  | Size, sent | Answers per second at most | while a title changes every second | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 3.54 KiB, 1.78 KiB | at least 181,445 (181,002–247,385) | 161,219 (158,562–161,862) | 1.29 (1.26–1.74), 2.47 (2.3–3.18), 2.57 (2.49–3.29) | 1.16 (1.02–1.5), 1.96 (1.8–2.26), 2.97 (2.93–3.4) | 1.46 (1.33–1.51), 2.66 (2.64–2.75), 3.52 (3.12–3.52) |
| EmDash | 3.9 KiB, 3.9 KiB | 17,308 (17,146–17,513) | 17,044 (17,043–17,168) | 1.78 (1.76–2.23), 3.31 (3.24–3.33), 4.01 (3.83–4.86) | 1.97 (1.74–2.03), 3.65 (3.44–3.69), 5.65 (5.3–6.32) | 2.16 (1.85–2.18), 4.95 (4.33–5.13), 11.3 (10.9–12.8) |
| Gesso | 15.2 KiB, 5.23 KiB | 26,092 (25,715–26,352) | 27,225 (26,998–27,238) | 1.89 (1.86–1.95), 2.75 (2.74–2.83), 3.85 (3.83–4) | 1.61 (1.53–2), 3.18 (2.94–3.51), 3.88 (3.46–8.54) | 1.96 (1.92–2.15), 3.7 (3.59–4.04), 4.93 (4.52–5.11) |
| Ghost | 28.5 KiB, 7.83 KiB | 271 (268–271) | 274 (271–278) | 7.34 (7.3–7.4), 8.86 (8.83–8.94), 12.1 (11.4–17.7) | too many | too many |
| WordPress | 101 KiB, 23.3 KiB | 110 (108–112) | 109 (109–110) | 19.3 (18.5–19.4), 20.4 (20–20.6), 27.5 (25.2–28.3) | too many | too many |
| WordPress with a page cache | 101 KiB, 19.6 KiB | at least 139,739 (137,696–141,288) | at least 129,456 (127,356–129,979) | 1.37 (1.23–1.73), 2.64 (2.34–3.17), 3.25 (2.54–3.68) | 1.38 (0.86–1.56), 1.95 (1.91–2), 3.15 (3.05–3.17) | 1.45 (1.33–1.48), 2.85 (2.71–2.85), 3.07 (3.03–3.5) |

### The list on the website

|  | Size, sent | Answers per second at most | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 1.9 KiB, 0.85 KiB | at least 186,198 (185,753–187,183) | 1.26 (1.17–1.35), 2.58 (2.35–2.69), 2.73 (2.49–2.8) | 1.42 (0.93–1.52), 1.89 (1.86–1.98), 3.02 (2.86–3.27) | 1.32 (1.27–1.37), 2.66 (2.61–2.8), 3.21 (3.1–3.31) |
| EmDash | 1.88 KiB, 1.88 KiB | 18,586 (18,479–18,623) | 2.02 (1.72–2.03), 3.04 (2.96–3.08), 4.11 (3.64–4.24) | 1.43 (1.38–1.8), 3 (2.95–3.36), 4.17 (4.13–4.45) | 1.87 (1.74–2.11), 3.75 (3.73–4.09), 7.36 (7.11–9.39) |
| Gesso | 12.1 KiB, 3.44 KiB | 35,171 (34,771–35,293) | 1.7 (1.6–1.75), 2.65 (2.58–2.91), 3.48 (3.42–5.05) | 2.14 (1.64–2.35), 3.59 (2.93–3.67), 3.85 (3.77–3.88) | 2.08 (1.96–2.22), 3.75 (3.56–3.91), 4.6 (4.48–4.79) |
| Ghost | 29.6 KiB, 6.09 KiB | 135 (135–136) | 9.62 (9.52–9.73), 11.4 (11.2–11.5), 21.5 (20.2–22) | too many | too many |
| WordPress | 141 KiB, 36.2 KiB | 70 (70–72) | 29 (28.7–29.1), 33.4 (32.3–34), 42.1 (40–44.6) | too many | too many |
| WordPress with a page cache | 141 KiB, 30.9 KiB | at least 129,079 (128,304–129,558) | 1.48 (1.41–1.68), 2.63 (2.44–3.15), 3.28 (2.6–3.45) | 1.16 (0.93–1.55), 1.98 (1.92–2.46), 3 (2.6–3) | 1.46 (1.38–1.47), 2.86 (2.7–2.88), 3.42 (3.19–3.45) |

### A post from the content API

|  | Size, sent | Answers per second at most | while a title changes every second | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Directus | 3.31 KiB, 3.31 KiB | 1,120 (1,118–1,151) | 889 (883–913) | 5.77 (5.25–5.86), 7.08 (6.92–7.59), 9.14 (7.87–9.41) | 2.58 (2.38–2.82), 5.58 (5.4–5.74), 6.65 (5.89–7.23) | too many |
| Gesso | 3.39 KiB, 1.7 KiB | 49,482 (49,384–49,771) | 46,544 (46,129–46,841) | 1.69 (1.55–1.85), 2.77 (2.52–2.89), 3.3 (3.28–3.35) | 1.87 (1.71–2.17), 3.14 (2.99–3.46), 3.49 (3.16–3.58) | 1.97 (1.79–2.04), 3.59 (3.31–3.68), 4.6 (4.33–4.81) |
| Ghost | 4.11 KiB, 1.98 KiB | 1,385 (1,362–1,398) | 1,388 (1,371–1,395) | 6.2 (6.07–6.57), 8.43 (8.36–8.64), 13.3 (9.62–14) | 2.67 (2.52–2.74), 5.31 (5.17–5.72), 11.6 (11.3–16.3) | too many |
| Payload | 3.52 KiB, 1.74 KiB | 3,153 (3,123–3,160) | 3,003 (2,983–3,038) | 3.96 (3.88–4.21), 5.77 (5.54–5.87), 10.8 (10.6–13) | 3.18 (3.15–3.35), 7.78 (7.55–7.93), 20.2 (17.9–20.2) | 3.42 (3.22–3.46), 13.5 (12.6–14.4), 45.5 (44.1–66.1) |
| Strapi | 3.51 KiB, 1.75 KiB | 2,791 (2,770–2,793) | 2,726 (2,720–2,741) | 4.33 (4.3–4.37), 6.11 (6.07–6.14), 8.33 (8.02–9.62) | 2.48 (2.28–2.51), 4.95 (4.56–5.14), 13.1 (11.9–14.4) | 2.69 (2.6–2.91), 22.6 (20.7–24.5), 32.6 (29.4–72.9) |
| WordPress | 5.31 KiB, 2.29 KiB | 282 (281–282) | 279 (278–281) | 9.55 (9.55–9.66), 10.8 (10.6–11), 12.7 (12.3–13.5) | too many | too many |

Payload had an index for the address of a post here, and Strapi had none. `bench/` gives
it one now, and how much that changes was not measured.

### The list from the content API

|  | Size, sent | Answers per second at most | 50 per second: median, 95 %, 99 % (ms) | 500 per second: median, 95 %, 99 % (ms) | 2,000 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Directus | 34.8 KiB, 34.8 KiB | 886 (880–899) | 6.18 (6.1–6.2), 8.15 (8.04–8.72), 10.1 (9.43–10.7) | 2.79 (2.76–2.83), 5.66 (5.61–5.86), 7.46 (6.77–7.54) | too many |
| Gesso | 35.7 KiB, 14.3 KiB | 51,483 (51,452–51,917) | 1.6 (1.55–1.6), 2.86 (2.57–2.97), 3.21 (3.05–3.46) | 1.76 (1.63–1.78), 3.05 (3–3.06), 4 (3.99–4.11) | 2.17 (1.81–2.21), 3.64 (3.38–3.74), 4.63 (4.52–4.66) |
| Ghost | 43.2 KiB, 14.9 KiB | 528 (525–534) | 6.1 (6.06–6.33), 7.83 (7.57–7.92), 14.2 (11.9–15.9) | 4.28 (4.11–4.36), 83 (80.1–120), 122 (120–144) | too many |
| Payload | 35.7 KiB, 13.8 KiB | 1,658 (1,628–1,663) | 5.75 (5.38–5.91), 10.4 (8.77–10.9), 23.3 (22.8–24.1) | 2.95 (2.95–3.18), 9.38 (9.35–10.8), 19.9 (19.4–20.3) | too many |
| Strapi | 36.4 KiB, 14.1 KiB | 1,396 (1,347–1,405) | 6.72 (6.61–6.95), 9.11 (8.77–9.2), 18.3 (13.1–18.4) | 2.71 (2.48–2.71), 10.4 (8.96–11.1), 23.5 (22.8–23.8) | too many |
| WordPress | 54.9 KiB, 17.5 KiB | 132 (126–132) | 16.1 (16.1–16.5), 17.9 (17.8–18.2), 23.5 (20.1–23.9) | too many | too many |

### In a browser

|  | A post, all files | requests | asks other hosts |
| --- | ---: | ---: | ---: |
| Astro, static | 2.45 KiB | 2 | none |
| EmDash | 15.3 KiB | 3 | none |
| Gesso | 5.79 KiB (5.78–5.79) | 1 | none |
| Ghost | 99.9 KiB | 9 | cdn.jsdelivr.net |
| WordPress | 445 KiB | 8 | none |
| WordPress with a page cache | 441 KiB | 8 | none |

Ghost looks lighter here than it is for a visitor: the files that its page takes from
cdn.jsdelivr.net are not in the 99.9 KiB, as the browser found no other computer.

Other work on the computer while nobody was there: 5.4 % (4.4–9.2) of all its cores.

### The screen to change a post

Measured on 27 December 2026 (UTC) on the same computer with the same versions, three
rounds, each system in another place each time. Every system was started, left alone for
ten seconds and asked once for each post before a browser opened it. Between the two
openings the browser kept its files. The time ends when the title and the text can be
seen. "Loaded" counts what was there completely by then, and not what came from the cache.

|  | First time | again | Loaded the first time | requests | Loaded again |
| --- | ---: | ---: | ---: | ---: | ---: |
| Directus | 856 ms (855–880) | 434 ms (426–438) | 9,688 KiB | 77 | 21.1 KiB |
| Ghost | 802 ms (799–816) | 146 ms (128–149) | 2,837 KiB (2,836–2,837) | 125 | 9.91 KiB (9.91–10.4) |
| Payload | 258 ms (248–275) | 36 ms (35–75) | 262 KiB | 14 | 23.4 KiB (23.3–402) |
| Strapi | 891 ms (877–899) | 256 ms (243–265) | 2,058 KiB | 40 | 28.9 KiB |
| WordPress | 502 ms (500–519) | 481 ms (472–487) | 4,941 KiB (4,941–4,943) | 157 (157–158) | 126 KiB |

Other work on the computer meanwhile: 3.4 % (2.9–8.5) of all its cores. The files are in
[2026-12-27-browser/](../2026-12-27-browser/). The size, the files and the other hosts of the
pages for visitors came out as in the table before, within 30 bytes, so that one stays.

These screens are not alike. Payload and Directus show the text in a plain field, and
Strapi in one for Markdown. WordPress and Ghost, as Gesso, open an editor that shows it as it
will look, which is more to load. That favours the first three.

With MariaDB, WordPress opened it in 502 ms (500–523) and again in 491 ms (490–503). With
MySQL it took 508 and 495 ms in the same run, whose files are in
[2026-12-27-mariadb/](../2026-12-27-mariadb/).

## Not measured

- The content API of EmDash. It has one that asks for a key.
- How fast WordPress is with MariaDB. Only its memory, processor time, start and the
  screen above were measured.
- The screen to change a post in Gesso, with the repaired script. WordPress with a page
  cache was left out there too, as its setup loads a plugin from the internet. The page
  cache does not keep that screen.
- Lighthouse, pictures, https, a real network, more than 500 posts, several editors
  at once.
- The editor of EmDash, which only lets people in with a passkey.
- One computer only, and none with Linux itself or an Intel or AMD processor.

## Do it again

```sh
cd bench
node run.mjs gesso strapi astro payload directus wordpress emdash wordpress-cache ghost \
  --browser <Chromium>
node report.mjs
```

This run also had `--linux <gesso>`, with a program built from commit `e8ea6949`
(SHA-256 `98e245a8d8c70803fe296eb0a334df6ee87d8ef2ca4050be13295225ac5c63f9`). Without
it the image is built from the checkout. `node bench/report.mjs
docs/benchmarks/2026-12-26` prints the tables above from the files, and
`node bench/report.mjs --only-browser docs/benchmarks/2026-12-27-browser` the last one.
That run was `node run.mjs strapi astro payload directus wordpress emdash ghost
--only-browser --built --browser <Chromium>`, with Chromium 159.0.8154.6. The one with
MariaDB was the same command with `wordpress wordpress-mariadb`. The start and the
containers at rest were `node run.mjs strapi astro payload directus wordpress emdash
ghost wordpress-mariadb --only-rest --built`, and `node bench/report.mjs --only-rest
docs/benchmarks/2026-12-27-rest` prints their tables.

The names belong to their owners, who had no part in this. If you know one of these
systems better than we do, please correct its setup.
