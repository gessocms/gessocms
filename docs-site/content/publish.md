+++
title = "Publish"
description = "Publish a page in the editor, then write a static folder with gesso publish."
+++

Publishing a page copies its current draft (slug, title, tree, SEO) into a snapshot. Later edits stay on the draft until you publish again. Visitors and the public API only see the snapshot. Unpublishing clears it. The draft is kept.

In the editor, select **Publish**, review the checklist and confirm publication for the open page. Owners and editors can use it. Contributors see **Check and send** instead, which opens the same checklist with **Send for review**, and viewers see it disabled. If the site [requires approval](@/governance.md#require-approval-before-publishing), the draft must be approved first. The button waits until pending saves have finished, and it refuses to publish while the last save failed. A published page keeps **Publish changes** (publish the draft again). **Menu** has **View live page** and **Unpublish**.

Publishing a page also rebuilds the managed public directory (`{data_dir}/public`, or `--public-dir`). So do due scheduled publishes, unpublishing, and changes to collections, themes, navigation and settings that visitors can see. That also holds for a change to many items or an import that stops halfway: what went live by then is on the site. Gesso serves that folder at `/` while `/editor/` and `/api/` stay available. Until a page is published, `/` redirects to `/editor/`. Owners and editors can download the same files as **Download static site (.zip)** under **Settings**. The zip is streamed, so its size does not matter, and publishing can go on while you download.

## Is it live?

After publishing, a card in the corner says what happened to the live site:

- **Is live.** Visitors see the new version. The card has the link, **Copy link** and **View page**.
- **Updating the live site.** The server is still writing files. You can keep working or close the tab: the update belongs to the server, not to the browser.
- **The live site was not updated.** The card gives the reason, for example a full disk. Your changes are saved, visitors still see the previous version, and **Try again** repeats the update.

The same card appears when an update in the background takes long or fails, and shows the progress of a deploy. If a host such as Netlify does not have the latest version, the card says so. **Settings → Live site** shows the current state at any time.

Only pages that changed are rendered again, together with the pages that show a changed collection, theme or navigation. Everything else is kept as it is. The new version replaces the old one in one step, so visitors never see half an update. Next to the public directory Gesso keeps `.public.gesso-cache` (what each page was made from) and, for sites with many files, `.public.gesso-spare` (the previous version, reused for the next update). Both are safe to delete while the server is stopped. The next publish is then a full one.

## Pages for items

A collection with an **address** gives every published item a page: a post of a collection at `blog` is at `/blog/my-first-post/`. The template of the collection lays it out. Until you publish a template, Gesso uses a plain layout with the title, the picture and all fields that hold something.

A list on a page or template can be split over several pages. The first keeps the address of the page, the next are `/blog/page/2/` and so on, with links between them that work with a keyboard and a screen reader. On a template, a filter with the current item makes pages such as "all posts by this author".

When you publish an item, Gesso renders its page and everything that shows it: lists, pages of items that refer to it, feeds and the sitemap. Unpublishing takes all of that away again. The sample items of a new site are drafts: they stay offline until you publish them, or a page that lists them.

A site can have thousands of long articles. Beyond 16 MB, their text waits in a temporary file next to the public directory while the site is updated, so memory use does not grow with what you have written.

## Check before you publish

Visitors only see what is published. When a list on the page would be empty, a link would lead nowhere, or the site has no front page yet, the drafts that are missing are named under **Publish these too**. Those with a tick go out in the same step, and nothing goes out that is not named there.

The checklist looks at the page as visitors would get it. It names missing alt text, links to pages that do not exist or are drafts, connections that no longer work, and references to items that are not published. A dead link of the menu or of the item template is named as such, because it is the same on every page. Something that would stop publishing is marked, and **Publish** waits until it is fixed. **Preview the finished page** opens the draft in a new tab, exactly as it will be written. Scripts, forms and embedded videos do not run there.

**Publish these too** lists drafts that visitors would miss, each with what its own check says. What another ticked draft settles is left out. A page that still has contact data of a starter, such as `hello@example.com`, is on the list but not ticked: tick it when it is ready. Colors that make a text hard to read are only checked on the page you have open.

## Public address and language

Set the **Public address** of the site under **Settings** before you publish for the first time, for example `https://www.example.com`. Canonical links, `sitemap.xml`, `robots.txt`, feeds and social cards need it. The server can set a default with `--site-url` or `GESSO_SITE_URL`, which the setting overrides. While there is no address, Gesso leaves out the canonical links and the sitemap. It never publishes `localhost`. The checklist and **Deploy now** remind you. If the address has no ending such as `.com`, Gesso asks before it saves it, because visitors could not find it.

**Language** sets the `lang` attribute of every page, and `dir="rtl"` for languages written from right to left.

## Home page

The page with an empty slug is what visitors see at `/`. Choose another with **Make home page**, see [Editor](@/editor.md#name-and-address). If you unpublish it or move it to the trash, Gesso warns you and offers another published page for its place. Without one, `/` shows the name of the site with links to its published pages, and all other pages stay up.

## Export a folder

You can also write a separate folder:

```sh
gesso publish --out dist
```

`--out` is created if it is missing. If it already exists it must be empty or be a previous publish, and it must not overlap the data directory. One site in the database is enough. Several sites need `--site` (id or domain). `--base-url` (for example `https://example.com`) sets canonical URLs, `sitemap.xml`, and `robots.txt`. Without it, gesso uses the public address from **Settings**, then `GESSO_SITE_URL`, then the domain of the site. With none of these it leaves out canonical links and the sitemap. `--pretty` indents the HTML. `--data-dir` is the same flag as the server.

The folder contains one `index.html` per published page, inline CSS, `sitemap.xml`, `robots.txt`, `404.html`, used media, stored web fonts, `_headers` with the site's security policy, `_redirects` plus a small redirect page per old address when there are any, and `.br` and `.gz` copies of text files. `404.html` has the theme, header and footer of the site. Collection lists expand to published items. Appearance (theme, nav, header/footer) and enabled first-party extensions are applied at export. The HTML has no editor scripts. It has no scripts at all unless you turn on measurements or add an analytics service. Do not reverse-proxy the editor port as the public site. Serve `dist/` from a file host or CDN.

Every page marks its own content with one `<main>` landmark for screen readers. When the site has a header, the first press of the Tab key shows a link that skips it, in the language of the site.

To send the site to Cloudflare Pages, Netlify, S3/R2 or a webhook, use **Deploy** under **Settings**. See [Deploy](@/deploy.md#editor-deploys). Hosted forms and opt-in analytics POST to the running process, not to the static files.

## Search and social previews

Choose **SEO** in the page editor, or open **Analytics → SEO** and choose a page. Set an SEO title to change the browser title without renaming the page. Leave it blank to use the page title. The social title and description fall back to the search fields. Provide an absolute public image URL for the social card. Gesso exports Open Graph and Twitter card metadata from these settings. The editor previews approximate how a link might appear. External images are represented by their hostname to keep the editor from contacting third parties.

Choose **Save SEO draft** before leaving the panel. **Edit page** opens the page for publishing. Publish the draft to put the settings live. Saving these settings alone leaves the last published version intact.

## Items in search results

An item has its own title, description, image and indexing setting. For what you leave empty, Gesso takes the fields named in the settings of the collection, then the first text and the first picture of the item. Item pages carry a canonical link, Open Graph and Twitter tags, and structured data (`Article` and `BreadcrumbList`).

## Feeds

Turn on the feed in the settings of a collection to publish `/blog/feed.xml` (RSS) and `/blog/feed.json` with its newest items. The site needs a public address, and the collection an address and access through the public API. Every page links to the feeds so that readers find them. Items with **Exclude from search** are left out. When the collection gets another address, the old addresses of its feeds lead to the new ones.

## Search file

**Settings → Publish a search file** writes `/search.json`, a compact list of the text of every page and item, for a search box that runs in the browser. It is off at first. Pages excluded from search, and collections kept out of the public API, are not in it.

`fields` names the columns: `{ "fields": ["url", "title", "section", "description", "text"], "language": "en", "pages": [["/blog/my-first-post/", "My first post", "Posts", "…", "…"]] }`.

## Canonicals and the sitemap

Leave **Canonical URL** blank to use the page's public URL. The preview uses the site settings. If you override the origin with `--base-url`, check the final HTML using that origin. Enter an absolute HTTP or HTTPS URL to identify another preferred copy. Each export rebuilds `sitemap.xml` from the published snapshots, skipping pages that point to another canonical URL and pages marked **Ask search engines to exclude this page**. The exclusion option emits `noindex,nofollow`. The page remains publicly accessible.

## Redirect old links

When you change the address of a published page and publish it again, the old address keeps working: it leads to the new one. The same goes for an item with an address of its own, and for all items when you change the address of their collection. Rename it several times and every old address goes straight to the current one. If a page takes an address that was a redirect, the page wins. In the trash a page or an item keeps its old addresses, but they lead nowhere. They work again once it is restored and published, except those that something else has taken since.

You can also enter up to 25 addresses under **Old addresses** in the SEO settings of the destination page, one per line. For example, enter `/old-studio` to send visitors from `/old-studio/` to the current page. An old address may look different from the addresses Gesso makes, because it often comes from another system: `/2019/03/My_Post.html` and `/?p=12` are fine. It can be up to 512 characters long, with one query. If two match, the one with the query wins, then the same spelling, then the same words in other capitals. An old address never hides a page, a file of the site or a reserved name such as `/media`. Gesso says what is in the way.

Gesso itself answers with HTTP 301. An export and a deploy carry the same rules in `_redirects`, which Cloudflare Pages and Netlify apply, and a script-free HTML refresh with a link in each old folder for every other host. If you want a real 301 there, configure the server or CDN. Hosts cannot tell queries apart, so an address such as `/?p=12` works only where Gesso itself serves the site. The checklist before publishing names the old addresses that a connected host cannot forward. Verify the deployed response with `curl -I https://example.com/old-studio/`. To remove a redirect, delete the address and publish the destination again.
