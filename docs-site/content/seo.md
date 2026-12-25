+++
title = "SEO, media & forms"
description = "Draft SEO, social cards, sitemaps, redirects, media, hosted forms, and opt-in analytics."
+++

This page covers search metadata, the media library, hosted forms, and privacy-first analytics. Canvas editing is in [Editor](@/editor.md). Static export details are in [Publish](@/publish.md).

## Draft SEO metadata

Choose **Google and sharing** in the page editor, or the same entry in its **Menu**. Set:

| Field | Stored as | Limits |
| --- | --- | --- |
| Name in search results | `title` | Optional. Empty uses the page title. Max 160 characters. |
| Short description | `description` | Max 500 characters. Emitted as `<meta name="description">`. |
| Original address | `canonical` | Absolute `http://` or `https://`, no credentials, no fragment. Empty uses the public page URL. |
| Keep this page out of search results | `noindex` | Emits `noindex,nofollow`. The page stays reachable. |
| Name / Description when shared | `social_title`, `social_description` | Fall back to the search fields. |
| Picture when shared | `social_image` | Absolute HTTP(S) URL. Export writes Open Graph and Twitter card tags. |

Choose **Save** before leaving. Visitors and search engines see the change once you publish the page: until then a live page says **Changes not published**.

The editor previews approximate search and social cards. External image URLs are shown by hostname so the editor does not fetch third-party bytes.

**Statistics → Google** checks titles and slugs, including drafts. Open a page for a five-point checklist (title length, uniqueness, URL, main heading, image descriptions). **Recheck page** after you save. Decorative pictures can do without a description.

## Canonicals, sitemaps, redirects

Leave **Original address** blank to use the web address of the site plus the path of the page. The address comes from **Settings → Web address of the site**, else from `GESSO_SITE_URL`, else from the domain of the site. `gesso publish --base-url` overrides all three. Without an address, pages carry no canonical link and there is no `sitemap.xml`.

Every publish brings `sitemap.xml` up to date with the **published** pages and items. Those with `noindex` or a canonical that points at another URL are left out, and so are the later pages of a list. A site with very many pages gets an index with several sitemaps. `robots.txt` points at that sitemap.

Renaming a published page redirects its old address by itself. You can also enter up to 25 addresses the page had before, for example on another system, under **Old web addresses**, one per line. Gesso answers with a 301. Exports and deploys carry `_redirects` (forced 301s for Cloudflare Pages and Netlify) and a script-free HTML refresh in each old folder. Other hosts need a 301 at the CDN. See [Publish](@/publish.md#redirect-old-links).

## Pre-publish link checks

Before a page goes online, Gesso checks it, and [asks when something is new](@/publish.md#check-before-you-publish). It waits for pending saves, then checks the title, description, indexing preference, main heading, images, and empty or placeholder links. For paths such as `/`, `/about` and `/docs/setup` it compares the page being published, live pages, and redirects. Missing pages and draft-only destinations are flagged separately. External URLs and nested paths are skipped. Problems can be solved from the panel. Those that are only a warning, such as a page that is deliberately kept out of search results, do not hold up publishing.

## Media library

**Menu → Media**. Images, documents, audio and video; [Editor](@/editor.md#media) lists the formats and limits. For images the server sniffs magic bytes (it ignores filename and `Content-Type`), re-encodes rasters so EXIF / XMP / ICC do not survive, and writes 480 / 960 / 1600 px variants when the original is wider. SVGs go through an allow-list sanitizer.

Search by file name or description; combine with a format filter. **Unused only** finds files that no page, item, saved version, shared part, form, plugin or site setting uses. External sites can still depend on them. The filter never deletes.

Select an asset for dimensions, size, description, generated widths, and a full-size download. **Used in** lists the pages, items, shared parts, forms and plugins that use the original or a variant, and whether visitors see it.

**Replace in drafts** swaps the file in the blocks, links, text, content type fields and social preview images of saved drafts. Original files, the descriptions given in a block, and published snapshots stay. Review and publish those pages and items again.

New PNG uploads and imports get a second lossless compression pass on each full-size image and responsive size (up to 4 megapixels, baseline encoding up to 4 MiB). The smaller encoding is kept. WebP is re-encoded losslessly. JPEG uses quality 85.

Every JPEG and PNG also gets a WebP version in each size, which published pages offer to browsers next to the original format. Photos are compressed at quality 80, typically to well under half the size of the JPEG. Drawings, logos, screenshots and transparent images stay lossless. A WebP version that is not smaller is dropped. Images uploaded before Gesso did this are converted in the background after an update, and the site is published again when they are done. Gesso does not write AVIF: with the encoders available in Rust, one 1600 px image takes about five times as long as WebP and saves about a quarter more.

Viewers can list; they cannot upload, replace, or delete. Public URLs: `/media/<hash>.png`.

## Hosted forms

**Messages → New form**. Up to 30 fields (`text`, `email`, `textarea`, `select`, `checkbox`, `tel`, `url`, `number`), 100 forms per site. Share the public link from the **running** Gesso process (`GET /forms/{id}`). Anyone with the link can POST while the form is active. Closing a form stops submissions and keeps existing rows. Owners and editors can create and close forms.

The form, its error messages and the thank-you page have the theme, header, menu, footer and language of the published site, and a way back to it. They change when the site is published, like its pages. While nothing is published, or when the site is not the one this server publishes, they use the default theme. Gesso has its own words in every language that the site settings offer, and uses English for others. Analytics and other code of your site stay off these pages, because of what people type there.

Fields that may stay empty are marked as optional. A drop-down list starts without a choice, and number fields take decimals. If something is wrong, the form comes back with everything that was typed and a message at each field.

Only the **owner** can read messages and **Download as a table**, a CSV file. A static export cannot receive responses; keep Gesso reachable (behind your proxy) if you need the inbox.

Field limits: text 500 characters, email 254, textarea 1000, select option 80, tel 32, URL 2048, number 40. Public POST is `application/x-www-form-urlencoded` with `field0`…`fieldN`. CSRF tokens are not required. `Origin` (or `Referer` if Origin is absent) must match `GESSO_ORIGIN`, this Host, the site domain, or origins listed in form settings.

Each form includes a hidden honeypot. Optional Cloudflare Turnstile, allowed origins and email notices (Resend or SMTP) are per form under **Settings**. Only an owner sees or changes them. Changing the SMTP host, port or username clears the saved password; enter it again for the new server. Submissions are never deleted to make room: a form stops accepting responses at its cap (default 100,000) with HTTP 507. Per-IP and per-form rate limits return 429.

### Read, export and delete messages

**Messages** shows what came in through all forms, the newest first. A dot marks what you have not read, and the number in the menu says how many those are. It is your own: what another owner reads stays new for you. Open a message to read it whole, to answer by mail or to delete it. **Mark all as read** clears the number. Tick messages to mark or delete several.

Below the messages are the forms. **Read messages** beside a form shows only what came in through it. Its **⋯** menu has the settings, **Download as a table** for a CSV file, **Delete all messages** and **Delete form**, which removes the form with its messages. Only owners can read and delete messages. A deleted message is also removed from webhook deliveries that Gesso still stores. Exports and deletions are in the audit log.

To limit how long you keep personal data, set **Delete messages after (days)** in the form settings, from 1 to 3650. Gesso checks every hour. Leave it empty to keep messages until you delete them. Copies that already left the server, by email, webhook or export, are not affected, and neither are older backups.

## Analytics and Core Web Vitals

**Statistics → Your work** counts page creation, kept edits, and publishes for 7 / 30 / 90 UTC days. It measures editorial work, not visitors.

Counting page views and vitals starts **off**. As owner, open **Statistics** and choose **Count visits**. Gesso adds a small script to the site it serves, with the policy it needs, and rebuilds the site. There is no tag to paste. In a `gesso publish` folder on your own web server, forward `POST /metrics/{site_id}` to Gesso on the same origin, as the [Caddy and nginx examples](@/deploy.md) do. The ZIP download and deploys to static hosts leave the script out, because nothing there can receive the numbers. Turn it on only if your consent rules allow it.

The script sends one view per document load plus LCP, INP, and CLS. A random view id joins readings from that load only. Reloads count again. Browsers with Do Not Track or Global Privacy Control are ignored. No cookies, query strings, fragments, or persistent visitor ids. `data-pages` includes a homepage or simple slug so views can attach to a published page; omit it for site totals only.

Reports show the 75th percentile and sample count, up to 90 UTC days. Older rows are pruned when a new view arrives. **Stop counting and delete the numbers**, under **How visits are counted**, clears the site's measurements and takes the script out of the served site.

Treat the numbers as estimates. The collector is a public POST endpoint; rate-limit it at the proxy. Automated traffic can inflate counts; blocked scripts deflate them.

### Other analytics services

As owner, open **Statistics → Visitors → Count with another service**, choose a service and paste its ID. Gesso writes the tag and allows that service, and nothing else, in the site's security policy.

| Service | ID |
| --- | --- |
| Plausible | The domain, or the `pa-…` code from its script address |
| Fathom | Site ID, such as `ABCDEFGH` |
| Umami Cloud | Website ID (UUID) |
| GoatCounter | The first part of `code.goatcounter.com` |
| Simple Analytics | Empty, or the domain |
| Google tag | `G-…` or `GT-…`. Tag Manager containers (`GTM-…`) are refused, here and in the code for the head of every page: they can load any script. |
| Cloudflare Web Analytics | The site token |

Self-hosted copies of these services are not supported. **Code for the head of every page** under **Design → Colors and fonts → Icon and web font** still takes meta and verification tags. After you save, it lists every tag that was left out and why.

## Web fonts

Under **Design → Colors and fonts → Icon and web font**, paste the address of a font from Google Fonts, Bunny Fonts, Fontshare or Adobe Fonts. Gesso downloads the font when you save and serves it from your site, so visitors never contact the font service. If the download fails, pages link to the service and the panel says why; **Try again** repeats it. Adobe Fonts are always linked, because their licence does not allow copies.
