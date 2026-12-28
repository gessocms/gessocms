+++
title = "Address, language and time zone"
description = "Three settings that feeds, search engines and planned pages need."
weight = 40
[extra]
picture = "The settings of a site with its name, address, language and time zone"
caption = "Each field says what it is for."
group = "Set it up"
+++

1. **Open Settings, then Site**

<!-- picture -->

2. **Enter the web address of the site**
   With `https://` and without a page behind it, such as `https://www.example.com`.
3. **Check the language and the time zone**
   Planned pages go online by this clock.
4. **Save**

## Web address and language

Set the **Web address of the site** under **Settings** before you publish for the first time, for example `https://www.example.com`. Canonical links, `sitemap.xml`, `robots.txt`, feeds and social cards need it. The server can set a default with `--site-url` or `GESSO_SITE_URL`, which the setting overrides. While there is no address, Gesso leaves out the canonical links and the sitemap. It never publishes `localhost`. The card after publishing and **Deploy now** remind you. If the address has no ending such as `.com`, Gesso asks before it saves it, because visitors could not find it.

**Language** sets the `lang` attribute of every page, and `dir="rtl"` for languages written from right to left. On such pages Gesso holds phone numbers, mail addresses and a site name in Latin letters together, so that `+49 30 1234567` is not turned around.

## Time zone

**Settings → Time zone** is the time zone of the site. Every date and time that visitors read is in it, and so are the days and times you plan. Wherever you plan something, Gesso names the zone. A new site gets the zone of the browser it was made in.

A site from before Gesso had this setting keeps UTC, so nothing on it changes by itself. Owners are asked once on the overview whether to use the zone of their browser. When you choose a zone, or another one, the pages that show a date are written again. The public API and feeds name exact moments, so they do not depend on it.

Dates that came with an [import](@/run/import.md) and were only a day at the old site stay that day in every time zone. An import from before Gesso kept that apart did not say so. Gesso then asks before the zone changes: it says how many of these dates visitors would read as another day, with an example, and you say whether they are days or exact times.

## If it went wrong

- **View opens the address of the editor?** The web address does not lead to the site yet, or nobody has come by it since Gesso started. [Put your site on the internet](@/run/internet.md), then open the web address once.
- **Shared links have no picture, or there is no sitemap?** The web address is empty.
- **You cannot open this screen?** Settings are for owners.
- **Everything asks for a reason?** The site [asks for approval](@/run/approval.md), and these settings count from the moment you save.

## A second language

Then **Pages → Languages** lists what the site says, and where each translation stands. See [Translate a page](@/write/translate.md).
