# The same with 10,000 posts, measured on 31 December 2026

The same twelve setups as on the [page with 500 posts](../README.md), on the same computer
and in the same way, with twenty times as many posts: two processor cores and 2 GB of memory
for each. The versions and settings are listed there. It was three rounds, right after those
with 500 posts, each with the systems in another order. No answer failed. All files that the
run wrote are in this folder.

**A server with Linux will give other numbers.** The numbers are the median of three rounds,
and in brackets the least and the most.

## What more posts change

| | 500 posts | 10,000 posts |
| --- | ---: | ---: |
| Gesso: a new title is on the website | 25 ms | 31 ms |
| Gesso: a new post is on the website | 23 ms | 26 ms |
| Gesso: memory, nobody there | 13.8 MiB | 18.7 MiB |
| Gesso: pages of posts, per second | 112,000 | 82,000 |
| Gesso: posts from the content API, per second | 47,000 | 7,800 |
| EmDash: pages of posts, per second | 17,000 | 1,800 |
| WordPress with a page cache: a new title is on the website | 51 ms | 90 ms |
| Zola: a new title is on the website | 126 ms | 2.0 s |
| Astro: a new title is on the website | 0.9 s | 7.9 s |

## Where others do better

- **Most pages per second:** nginx with finished files. The sites made by Astro and Zola
  answered at least 168,000 times a second and WordPress with a page cache at least 134,000
  times. Gesso answered 82,000 times.
- **Memory:** nginx with the pages of Astro or Zola holds 3.8 MiB, and Gesso 18.7 MiB.
- **A change is on the website:** EmDash after 14 ms, Ghost after 28 ms, Gesso after 31 ms.
  A new post: EmDash after 12 ms, Gesso after 26 ms.
- **A change is in the content API:** Gesso is last with 26 ms. Payload needs 8 ms, Strapi
  and Directus 9, Ghost 18 and WordPress 21 to 24.
- **The screen to change a post:** Payload opens it in 0.27 s over a line of 40 ms and
  20 Mbit/s, and Gesso in 0.56 s.

## Where Gesso does better

- **Memory among the systems with an editor in the browser:** 18.7 MiB with nobody there.
  EmDash holds 57 MiB, and the others between 81 and 563.
- **Pages, without nginx and a page cache:** 82,000 a second. EmDash gave 1,800, Ghost 285
  and WordPress 100.
- **The content API:** 7,800 answers a second for one post, and 45,000 for the list. Payload
  gave 3,000 and 1,240, Strapi 2,770 and 600.
- **The screen to change a post, over that line:** 0.56 s the first time. Strapi needs 1.8 s,
  Ghost 2.2, WordPress 2.9, EmDash 3.1 and Directus 4.8.

## What has to be known

- **One post from the content API is six times slower than with 500 posts.** The test asks
  for all posts, one after the other. Gesso keeps finished answers in up to 8 MiB of memory
  (`--public-cache-mib`), and 10,000 posts need more than that, so most answers are worked
  out again. A website whose visitors read a few posts more than the others notices less.
- **The start of Gesso in the table, 3.7 s, is not a normal start.** The script fills a system
  and stops it at once. Gesso was then in the middle of publishing all pages and went on with
  that at the next start. Measured again after it had finished: 139 ms (133–146, three starts,
  [start/gesso.json](start/gesso.json)). With 500 posts it is 140 ms.

## All numbers

### At rest, and starting

|  | Memory, nobody there | Memory after the load | Processor, nobody there | Start |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 3.8 MiB | 4 MiB | 0 % | 160 ms (144–346) |
| Directus | 221 MiB (221–222) | 444 MiB (378–489) | 3.15 % (3.07–3.23) | 3,289 ms (2,725–3,929) |
| EmDash | 56.6 MiB (56.5–57.1) | 272 MiB (271–279) | 0.09 % (0.08–0.09) | 358 ms (333–818) |
| Gesso | 18.7 MiB (18.4–18.9) | 37.1 MiB (35.6–37.5) | 0.1 % (0.08–0.11) | 3,662 ms (3,402–5,213) |
| Ghost | 563 MiB (561–564) | 788 MiB (788–790) | 0.52 % (0.5–0.53) | 2,587 ms (2,274–3,810) |
| Payload | 81.3 MiB (80.5–84.7) | 352 MiB (344–355) | 0.61 % (0.46–0.61) | 1,940 ms (1,691–2,486) |
| Strapi | 133 MiB (133–134) | 388 MiB (381–396) | 1.22 % (1.2–1.22) | 1,574 ms (1,373–2,641) |
| WordPress | 489 MiB (487–491) | 631 MiB (631–659) | 0.43 % (0.4–0.45) | 1,569 ms (1,539–2,314) |
| WordPress with a page cache | 446 MiB (446–448) | 598 MiB (598–600) | 0.42 % (0.42–0.44) | 1,357 ms (1,293–2,342) |
| WordPress with MariaDB | 162 MiB (162–183) | 254 MiB (253–269) | 0.09 % (0.08–0.12) | 1,094 ms (1,025–1,876) |
| WordPress with the cache of nginx | 447 MiB (447–449) | 597 MiB (595–611) | 0.41 % (0.41–0.47) | 1,381 ms (1,316–2,041) |
| Zola | 3.8 MiB | 4 MiB | 0 % (0–0.01) | 196 ms (146–299) |

### Each container at rest

|  | Container | Memory | Processor |
| --- | ---: | ---: | ---: |
| Astro, static | build | 0.6 MiB | 0 % |
| Astro, static | web | 3.2 MiB | 0 % |
| Directus | cache | 10.1 MiB (9.8–10.1) | 0.76 % (0.76–0.77) |
| Directus | db | 30.6 MiB (30.6–31) | 1.07 % (0.96–1.09) |
| Directus | web | 180 MiB (180–181) | 1.31 % (1.22–1.51) |
| Ghost | db | 449 MiB (449–450) | 0.47 % (0.46–0.48) |
| Ghost | web | 114 MiB (112–114) | 0.05 % (0.05–0.06) |
| Payload | db | 24.4 MiB (24.4–24.5) | 0.58 % (0.44–0.59) |
| Payload | web | 56.9 MiB (56.1–60.3) | 0.02 % |
| Strapi | db | 34.8 MiB (34.8–35.6) | 0.98 % (0.92–1) |
| Strapi | web | 98.6 MiB (97.9–99.4) | 0.22 % (0.21–0.3) |
| WordPress | db | 437 MiB (437–439) | 0.43 % (0.4–0.44) |
| WordPress | php | 48.5 MiB (46.6–48.5) | 0.01 % |
| WordPress | web | 3.3 MiB (3.2–3.3) | 0 % |
| WordPress with a page cache | db | 425 MiB (425–427) | 0.42 % (0.41–0.43) |
| WordPress with a page cache | php | 18.3 MiB | 0.01 % |
| WordPress with a page cache | web | 3.3 MiB | 0 % |
| WordPress with MariaDB | db | 110 MiB (110–132) | 0.08 % (0.07–0.12) |
| WordPress with MariaDB | php | 48.6 MiB (48.6–48.8) | 0.01 % |
| WordPress with MariaDB | web | 3.3 MiB | 0 % |
| WordPress with the cache of nginx | db | 427 MiB (425–427) | 0.4 % (0.39–0.44) |
| WordPress with the cache of nginx | php | 18.3 MiB (16.4–18.4) | 0.01 % |
| WordPress with the cache of nginx | web | 3.9 MiB | 0.01 % (0.01–0.02) |
| Zola | build | 0.6 MiB | 0 % (0–0.01) |
| Zola | web | 3.2 MiB | 0 % |

### A new post, and a change, on the website

From sending it to the system until a visitor gets it. "Answer" is when the system said that it is done.

|  | New post: at its address | and in the list | answer | New title: at its address | answer |
| --- | ---: | ---: | ---: | ---: | ---: |
| Astro, static | 8,363 ms (7,571–10,620) | 8,370 ms (7,572–10,621) | 8,355 ms (7,563–10,608) | 7,929 ms (7,521–11,071) | 7,918 ms (7,511–11,064) |
| EmDash | 12 ms (9–39) | 46 ms (42–114) | 10 ms (7–36) | 14 ms (10–68) | 13 ms (8–54) |
| Gesso | 26 ms (22–53) | 27 ms (23–53) | 25 ms (21–51) | 31 ms (27–98) | 30 ms (25–95) |
| Ghost | 34 ms (26–566) | 46 ms (37–579) | 26 ms (17–558) | 28 ms (20–77) | 19 ms (13–63) |
| WordPress | 50 ms (46–56) | 81 ms (76–92) | 27 ms (24–30) | 41 ms (38–75) | 16 ms (16–44) |
| WordPress with a page cache | 72 ms (67–81) | 109 ms (104–121) | 45 ms (41–50) | 90 ms (78–175) | 60 ms (51–138) |
| WordPress with MariaDB | 44 ms (42–52) | 77 ms (73–95) | 22 ms (20–26) | 37 ms (36–80) | 14 ms (12–49) |
| WordPress with the cache of nginx | 48 ms (46–67) | 82 ms (78–114) | 26 ms (24–38) | 49 ms (41–90) | 19 ms (15–58) |
| Zola | 1,902 ms (1,836–2,645) | 1,904 ms (1,838–2,646) | 1,900 ms (1,834–2,640) | 2,024 ms (1,847–2,611) | 2,021 ms (1,846–2,605) |

Not in this table: Directus (it has no website of its own), Payload (it has no website of its own), Strapi (it has no website of its own).

### A new post, and a change, in the content API

From sending it to the system until a visitor gets it. "Answer" is when the system said that it is done.

|  | New post: at its address | and in the list | answer | New title: at its address | answer |
| --- | ---: | ---: | ---: | ---: | ---: |
| Directus | 9 ms (5–47) | 13 ms (8–53) | 5 ms (3–18) | 9 ms (6–187) | 6 ms (3–172) |
| Gesso | 21 ms (18–39) | 30 ms (27–52) | 18 ms (16–36) | 26 ms (23–30) | 25 ms (20–27) |
| Ghost | 23 ms (19–51) | 30 ms (24–68) | 21 ms (17–34) | 18 ms (16–33) | 15 ms (13–28) |
| Payload | 5 ms (3–11) | 7 ms (6–14) | 3 ms (2–9) | 8 ms (4–32) | 5 ms (3–30) |
| Strapi | 6 ms (6–12) | 11 ms (10–17) | 5 ms (4–10) | 9 ms (7–27) | 7 ms (6–24) |
| WordPress | 33 ms (32–38) | 51 ms (49–57) | 24 ms (23–29) | 24 ms (23–28) | 16 ms (15–19) |
| WordPress with MariaDB | 29 ms (28–43) | 48 ms (47–67) | 21 ms (20–30) | 21 ms (20–23) | 12 ms (12–14) |

Not in this table: Astro, static (it has no content API), EmDash (its content API asks for a key), WordPress with a page cache (its cache keeps pages and no answers of the API: see WordPress), WordPress with the cache of nginx (its cache keeps pages and no answers of the API: see WordPress), Zola (it has no content API).

### A post on the website

|  | Size, sent | Answers per second at most | while a title changes every second | 500 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 3.8 KiB, 1.91 KiB | at least 168,406 (168,202–171,638) | 111,659 (109,496–118,412) | 1.45 (1.35–1.55), 2.4 (2.28–2.85), 3.44 (3.07–9.27) |
| EmDash | 4.14 KiB, 4.14 KiB | 1,809 (1,769–1,816) | 1,678 (1,635–1,723) | 2.39 (2.12–2.64), 5.59 (4.63–6.45), 15 (14.2–36.9) |
| Gesso | 15.3 KiB, 5.26 KiB | 82,458 (78,576–83,751) | 81,888 (80,141–81,956) | 1.62 (1.51–1.76), 3.22 (2.82–3.3), 4.29 (3.98–4.56) |
| Ghost | 29.1 KiB, 7.97 KiB | 285 (279–289) | 249 (248–256) | too many |
| WordPress | 101 KiB, 23.5 KiB | 100 (96–100) | 99 (94–100) | too many |
| WordPress with a page cache | 101 KiB, 19.7 KiB | at least 134,339 (130,805–136,452) | at least 128,548 (126,176–130,077) | 1.46 (1.14–1.51), 2.8 (2.48–2.81), 4.23 (3.22–4.29) |
| WordPress with MariaDB | 101 KiB, 23.5 KiB | 97 (97–98) | 96 (95–97) | too many |
| WordPress with the cache of nginx | 101 KiB, 23.5 KiB | 4,897 (4,751–4,995) | 4,642 (4,445–4,760) | 2.26 (2.23–2.32), 3.86 (3.63–4.23), 10.6 (5.66–11.7) |
| Zola | 3.81 KiB, 1.91 KiB | at least 168,530 (166,787–217,622) | 113,067 (109,245–120,137) | 1.48 (1.18–1.62), 2.22 (2.02–2.65), 3.17 (2.33–4.85) |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 9.5 ms (9.3–9.6) | 4.7 MiB | 5.6 % of a core (3.1–8.6) | 4.5 MiB (4.5–4.6) |
| EmDash | 623 ms (622–639) | 251 MiB (251–253) | 54.1 % of a core (51.1–55.9) | 251 MiB (251–254) |
| Gesso | 23.7 ms (23.3–24.8) | 25.6 MiB (25.4–25.6) | 10.8 % of a core (10.5–11.7) | 26.5 MiB (26.1–27.8) |
| Ghost | 5,744 ms (5,658–5,809) | 768 MiB (764–770) |  |  |
| WordPress | 20,028 ms (19,979–20,739) | 639 MiB (637–640) |  |  |
| WordPress with a page cache | 11.1 ms (11–11.3) | 597 MiB (597–599) | 6.5 % of a core (5.8–6.6) | 597 MiB (596–599) |
| WordPress with MariaDB | 20,499 ms (20,352–20,569) | 278 MiB (276–292) |  |  |
| WordPress with the cache of nginx | 357 ms (355–362) | 594 MiB (593–595) | 40.1 % of a core (39.9–41.1) | 594 MiB (592–594) |
| Zola | 9.6 ms (9–9.6) | 4.7 MiB (4.5–4.7) | 4.7 % of a core (4.6–7.4) | 4.3 MiB (4.3–4.5) |

Not in this table: Directus (it has no website of its own), Payload (it has no website of its own), Strapi (it has no website of its own).

### The list on the website

|  | Size, sent | Answers per second at most | 500 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: |
| Astro, static | 2.03 KiB, 0.89 KiB | at least 180,773 (180,383–183,434) | 1.09 (0.84–1.29), 2.33 (2.07–2.61), 3.25 (2.92–3.34) |
| EmDash | 2.01 KiB, 2.01 KiB | 17,398 (17,021–17,788) | 1.71 (1.35–1.94), 3.48 (3.17–3.6), 7.67 (6.61–8.55) |
| Gesso | 12.7 KiB, 3.58 KiB | 124,506 (123,004–127,211) | 1.4 (1.4–1.41), 2.64 (2.59–3.39), 3.7 (3.63–3.81) |
| Ghost | 29.6 KiB, 6.05 KiB | 125 (123–128) | too many |
| WordPress | 140 KiB, 36 KiB | 65 (64–65) | too many |
| WordPress with a page cache | 140 KiB, 30.8 KiB | at least 160,473 (118,450–168,070) | 1.35 (1.01–1.54), 2.34 (2.31–2.69), 3.36 (2.9–3.49) |
| WordPress with MariaDB | 140 KiB, 36 KiB | 63 (63–64) | too many |
| WordPress with the cache of nginx | 140 KiB, 36 KiB | 4,933 (4,677–4,939) | 2.45 (2.31–2.61), 3.88 (3.6–3.94), 5.01 (4.96–11.7) |
| Zola | 2.3 KiB, 0.93 KiB | at least 181,641 (181,170–182,450) | 1.03 (0.89–1.31), 2.29 (1.91–2.62), 2.98 (2.01–3.46) |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Astro, static | 8.8 ms (8.7–8.8) | 4.9 MiB (4.8–4.9) | 4.7 % of a core (4.6–4.7) | 4.7 MiB |
| EmDash | 68.4 ms (67.4–70.2) | 277 MiB (276–280) | 24.7 % of a core (23.9–25.9) | 276 MiB (275–279) |
| Gesso | 15.7 ms (15.5–16) | 27 MiB (25.7–27.3) | 8.5 % of a core (7.8–8.9) | 27.7 MiB (26.5–28.3) |
| Ghost | 11,100 ms (11,050–11,221) | 789 MiB (785–789) |  |  |
| WordPress | 30,830 ms (30,372–31,030) | 649 MiB (649–683) |  |  |
| WordPress with a page cache | 10.5 ms (10.2–11.3) | 600 MiB (599–601) | 6 % of a core (5.3–6) | 599 MiB (599–600) |
| WordPress with MariaDB | 31,526 ms (31,157–31,639) | 279 MiB (279–295) |  |  |
| WordPress with the cache of nginx | 405 ms (404–428) | 600 MiB (598–604) | 47.7 % of a core (44.6–49) | 599 MiB (596–611) |
| Zola | 8.8 ms | 4.8 MiB (4.7–4.9) | 4.7 % of a core (4.6–4.7) | 4.8 MiB (4.7–5) |

Not in this table: Directus (it has no website of its own), Payload (it has no website of its own), Strapi (it has no website of its own).

### A post from the content API

|  | Size, sent | Answers per second at most | while a title changes every second | 500 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: | ---: |
| Directus | 3.58 KiB, 3.58 KiB | 1,122 (1,107–1,122) | 840 (837–841) | 2.46 (2.39–2.68), 5.39 (5.31–6.03), 16.9 (12.1–33.9) |
| Gesso | 3.66 KiB, 1.83 KiB | 7,766 (7,746–8,136) | 7,974 (7,800–8,541) | 2.15 (2.08–2.16), 4.48 (4.32–4.5), 5.72 (5.68–10.5) |
| Ghost | 4.45 KiB, 2.12 KiB | 1,365 (1,333–1,372) | 1,303 (1,294–1,320) | 2.57 (2.56–2.64), 5.49 (5.32–5.54), 15.1 (12.2–19) |
| Payload | 3.79 KiB, 1.86 KiB | 3,007 (2,923–3,030) | 2,783 (2,758–2,827) | 2.8 (2.48–3.06), 7.2 (5.54–7.96), 24.3 (13.3–26.2) |
| Strapi | 3.79 KiB, 1.87 KiB | 2,771 (2,715–2,774) | 2,659 (2,628–2,762) | 2.35 (2.06–2.54), 5.69 (3.61–5.75), 15.6 (12.5–19.3) |
| WordPress | 5.6 KiB, 2.42 KiB | 260 (238–269) | 263 (259–266) | too many |
| WordPress with MariaDB | 5.6 KiB, 2.42 KiB | 269 (265–270) | 267 (266–269) | too many |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Directus | 1,129 ms (1,120–1,149) | 477 MiB (471–477) | 57.3 % of a core (56.2–57.3) | 476 MiB (472–476) |
| Gesso | 227 ms (221–228) | 44.7 MiB (43.8–44.8) | 45.2 % of a core (42.4–48.1) | 45.1 MiB (44.1–45.4) |
| Ghost | 1,029 ms (1,028–1,057) | 792 MiB (787–793) | 67.7 % of a core (66–67.9) | 790 MiB (787–791) |
| Payload | 501 ms (500–514) | 340 MiB (337–340) | 57.8 % of a core (53.2–59.8) | 338 MiB (334–338) |
| Strapi | 510 ms (507–517) | 370 MiB (368–387) | 54.9 % of a core (52.3–56.7) | 371 MiB (368–387) |
| WordPress | 7,676 ms (7,409–8,370) | 650 MiB (649–683) |  |  |
| WordPress with MariaDB | 7,432 ms (7,399–7,549) | 279 MiB (279–295) |  |  |

Not in this table: Astro, static (it has no content API), EmDash (its content API asks for a key), WordPress with a page cache (its cache keeps pages and no answers of the API: see WordPress), WordPress with the cache of nginx (its cache keeps pages and no answers of the API: see WordPress), Zola (it has no content API).

### The list from the content API

|  | Size, sent | Answers per second at most | 500 per second: median, 95 %, 99 % (ms) |
| --- | ---: | ---: | ---: |
| Directus | 34.5 KiB, 34.5 KiB | 850 (850–869) | 2.79 (2.56–2.8), 6.18 (5.8–333), 32.4 (19.1–466) |
| Gesso | 35.5 KiB, 14.3 KiB | 45,020 (44,091–48,297) | 1.77 (1.66–1.97), 3.42 (3.31–3.71), 6.4 (3.64–6.88) |
| Ghost | 43 KiB, 14.9 KiB | 448 (444–448) | too many |
| Payload | 35.4 KiB, 13.8 KiB | 1,244 (1,239–1,282) | 3.15 (2.99–3.73), 15.2 (10.7–28.2), 58.8 (18.4–157) |
| Strapi | 36.2 KiB, 14.1 KiB | 604 (591–612) | 8.06 (7.94–8.58), 35.8 (34–57.8), 48.7 (45–79.2) |
| WordPress | 54.7 KiB, 17.5 KiB | 115 (114–119) | too many |
| WordPress with MariaDB | 54.7 KiB, 17.5 KiB | 114 (113–114) | too many |

|  | Processor time for 1,000 answers, at most per second | Memory meanwhile | Processor at 500 per second | Memory meanwhile |
| --- | ---: | ---: | ---: | ---: |
| Directus | 1,452 ms (1,432–1,463) | 466 MiB (462–471) | 64.6 % of a core (63.7–73.6) | 461 MiB (445–490) |
| Gesso | 41 ms (37.6–42) | 38.3 MiB (37.1–38.7) | 17.5 % of a core (16.7–18) | 39.4 MiB (38–39.5) |
| Ghost | 3,763 ms (3,740–3,771) | 793 MiB (790–794) |  |  |
| Payload | 1,387 ms (1,348–1,393) | 365 MiB (356–368) | 87.4 % of a core (83.1–91.7) | 360 MiB (350–364) |
| Strapi | 3,269 ms (3,239–3,353) | 389 MiB (382–394) | 164 % of a core (164–169) | 390 MiB (383–397) |
| WordPress | 17,307 ms (16,778–17,501) | 649 MiB (648–683) |  |  |
| WordPress with MariaDB | 17,550 ms (17,492–17,578) | 278 MiB (277–293) |  |  |

Not in this table: Astro, static (it has no content API), EmDash (its content API asks for a key), WordPress with a page cache (its cache keeps pages and no answers of the API: see WordPress), WordPress with the cache of nginx (its cache keeps pages and no answers of the API: see WordPress), Zola (it has no content API).

### In a browser (Chromium 149.0.7827.55)

|  | A post, all files | requests | asks other hosts |
| --- | ---: | ---: | ---: |
| Astro, static | 3.34 KiB | 3 | none |
| EmDash | 16.5 KiB | 4 | none |
| Gesso | 8.75 KiB | 2 | none |
| Ghost | 101 KiB | 10 | cdn.jsdelivr.net |
| WordPress | 447 KiB | 9 | none |
| WordPress with a page cache | 443 KiB | 9 | none |
| WordPress with MariaDB | 447 KiB | 9 | none |
| WordPress with the cache of nginx | 447 KiB | 9 | none |
| Zola | 3.34 KiB | 3 | none |

The screen to change a post, until its title and text are there to be changed:

|  | Over 40 ms and 20 Mbit/s: first time | again | On the same computer: first time | again | Loaded the first time | requests | Loaded again |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Directus | 4,832 ms (4,625–4,870) | 1,296 ms (1,266–1,316) | 482 ms (480–539) | 427 ms (422–427) | 9,691 KiB | 78 | 21.1 KiB |
| EmDash | 3,055 ms (3,011–3,107) | 282 ms (274–361) | 383 ms (331–449) | 199 ms (177–228) | 5,892 KiB | 31 | 34.8 KiB |
| Gesso | 562 ms (562–564) | 255 ms (253–299) | 122 ms (99–127) | 133 ms (115–140) | 324 KiB | 53 | 23.4 KiB |
| Ghost | 2,200 ms (2,147–2,260) | 336 ms (334–343) | 528 ms (508–533) | 156 ms (155–162) | 2,841 KiB | 126 | 13.9 KiB |
| Payload | 271 ms (264–271) | 136 ms (132–136) | 174 ms (108–182) | 69 ms (68–115) | 714 KiB (449–714) | 19 (16–19) | 25 KiB (25–289) |
| Strapi | 1,843 ms (1,824–1,857) | 512 ms (495–551) | 572 ms (532–572) | 254 ms (248–262) | 2,059 KiB | 41 | 30 KiB |
| WordPress | 2,882 ms (2,866–2,885) | 559 ms (553–560) | 560 ms (551–633) | 527 ms (525–557) | 4,943 KiB | 158 | 126 KiB |
| WordPress with a page cache | 2,870 ms (2,870–2,948) | 556 ms (545–646) | 537 ms (533–578) | 526 ms (519–528) | 4,943 KiB | 158 | 126 KiB |
| WordPress with MariaDB | 2,850 ms (2,850–2,872) | 581 ms (555–618) | 543 ms (543–619) | 517 ms (510–530) | 4,943 KiB | 158 | 126 KiB |
| WordPress with the cache of nginx | 2,884 ms (2,866–2,891) | 569 ms (557–591) | 550 ms (536–580) | 519 ms (518–528) | 4,943 KiB | 158 | 126 KiB |

Not in this table: Astro, static (nobody can edit in a browser), Zola (nobody can edit in a browser).

Other work on the computer while nobody was there: 9.15 % (7.8–21.2) of all its cores.
