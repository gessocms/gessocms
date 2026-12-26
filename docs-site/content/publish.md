+++
title = "Publish"
description = "Publish a page in the editor, then write a static folder with gesso publish."
+++

Publishing a page copies its current draft (slug, title, tree, SEO) into a snapshot. Later edits stay on the draft until you publish again. Visitors and the public API only see the snapshot. Unpublishing clears it. The draft is kept.

In the editor, select **Publish**. The first time, a panel says in one sentence what will happen and at which address, and asks once more. Later, [a change that raises no question](#check-before-you-publish) goes online at once. Owners and editors can publish. Contributors see **Send for review** instead. If the site [requires approval](@/governance.md#require-approval-before-publishing), the draft must be approved first. The button waits until pending saves have finished, and it refuses to publish while the last save failed. **Menu** has **View live page** and **Unpublish**.

Publishing a page also rebuilds the managed public directory (`{data_dir}/public`, or `--public-dir`). So do due scheduled publishes, unpublishing, and changes to content types, colors, fonts, the menu and settings that visitors can see. That also holds for a change to many items or an import that stops halfway: what went live by then is on the site. Gesso serves that folder at `/` while `/editor/` and `/api/` stay available. Until a page is published, `/` redirects to `/editor/`. Owners and editors can download the same files as **Download static site (.zip)** under **Settings**. The zip is streamed, so its size does not matter, and publishing can go on while you download.

## Where it stands

Pages and items say the same thing in the same words, in the editor, in lists, on the overview and in the calendar:

| | What visitors see | What waits |
| --- | --- | --- |
| **Draft** | nothing | |
| **Scheduled: May 7, 2027, 9:00 AM** | nothing yet | it goes online then |
| **Live** | what is in the draft | |
| **Live. Changes not published** | an earlier version | your changes |
| **Live. Changes go online May 7, 2027, 9:00 AM** | an earlier version | your changes, planned |
| **…, without later edits** | | the plan holds the text as it was when somebody scheduled it, and the draft has changed since |

Beside these, a label says **Offline from May 7, 2027, 9:00 AM** when it has an [end date](@/editor.md#end-dates), or **In a release** when it goes online [with others](@/editor.md#releases).

Gesso compares the draft with what visitors see. Undo your edits, and the page says **Live** again. A review is a second label beside these, never in their place: a page can be live and wait for a review of its changes.

The filters overlap for the same reason. A live page with a planned change is under **Live**, **Changes not published** and **Scheduled**. Under **Drafts** are only those that visitors cannot see and that nobody has planned.

## Is it live?

After publishing, a card in the corner says what happened to the live site:

- **Published.** Visitors see the new version. The card has **View**, **Copy link** and, when there was an earlier version, **Put the old version back online**.
- **Updating the live site.** The server is still writing files. You can keep working or close the tab: the update belongs to the server, not to the browser.
- **The live site was not updated.** The card gives the reason, for example a full disk. Your changes are saved, visitors still see the previous version, and **Try again** repeats the update.

The same card appears when an update in the background takes long or fails, and shows the progress of a deploy. If a host such as Netlify does not have the latest version, the card says so. **Settings → Live site** shows the current state at any time.

## Put the old version back

Right after publishing a change, **Put the old version back online** makes visitors see what they saw before. Your draft stays as it is and says **Changes not published**. If another page has taken the old address in the meantime, Gesso says which one and changes nothing. If somebody published again after you, it says that too.

When you publish one page or item at once, the messages to webhooks and to a connected host wait for 30 seconds. The card says so: "Your host gets it in 30 seconds." Put the old version back within that time, and nobody outside hears of the new one. After that, messages may have left, and Gesso says so. What somebody has already read, or a feed reader has fetched, cannot be called back.

**Back to what is live** goes the other way: it makes the *draft* the same as what visitors see. It is in the menu of the page and beside the list of changes. **Undo** brings it back right after, and it is kept in the [history](@/editor.md#history).

Only pages that changed are rendered again, together with the pages that show a changed content type, or colors, fonts or a menu that changed. Everything else is kept as it is. The new version replaces the old one in one step, so visitors never see half an update. Next to the public directory Gesso keeps `.public.gesso-cache` (what each page was made from) and, for sites with many files, `.public.gesso-spare` (the previous version, reused for the next update). Both are safe to delete while the server is stopped. The next publish is then a full one.

## Pages for items

A content type with an **address** gives every published item a page: a post of a content type at `blog` is at `/blog/my-first-post/`. The layout of the content type lays it out. Until you publish one, Gesso uses a plain layout with the title, the picture and all fields that hold something.

A list on a page or template can be split over several pages. The first keeps the address of the page, the next are `/blog/page/2/` and so on, with links between them that work with a keyboard and a screen reader. On a template, a filter with the current item makes pages such as "all posts by this author".

When you publish an item, Gesso renders its page and everything that shows it: lists, pages of items that refer to it, feeds and the sitemap. Unpublishing takes all of that away again. The sample items of a new site are drafts: they stay offline until you publish them, or a page that lists them.

A site can have thousands of long articles. Beyond 16 MB, their text waits in a temporary file next to the public directory while the site is updated, so memory use does not grow with what you have written.

## Check before you publish

A change goes online at once when all of this is true:

- visitors see the page or the item already,
- nothing keeps it from being published, and your change brought no new problem,
- it brings no other drafts along,
- it needs no review,
- the draft holds only changes that you made or kept.

Problems that visitors saw before are not asked about again. The card says "1 older problem on this page" and leads to it.

Otherwise the publish panel opens. From top to bottom it has one sentence about what will happen, changes by others that go online with yours (**Also goes online: changes by Ana**), a plan that ends with it, the problems, each with the button that solves it, the drafts that can go out in the same step, **Show in the menu** for a page that the menu does not lead to (for the first post: **Show “Posts” in the menu**, ticked, because nobody finds the posts otherwise), and **When**: now or on a day you choose. The button says **Publish** or **Schedule**.

Exactly what the panel shows goes online. When somebody changes one of these drafts while you read, Gesso puts nothing online, names the draft and shows it again. That holds for every way to publish, also for [scripts](@/api.md#what-you-were-shown).

A text keeps the names of those who wrote it until it is public, also when undo, an older version or a copy brings it back: a block pasted on another page, a shared part made of a section, a duplicated post.

Drafts that an agent such as Claude made, and that nobody has read, say so in the panel and in the lists. They are never ticked for you.

Visitors only see what is published. When a list on the page would be empty, a link would lead nowhere, or the site has no home page yet, the drafts that are missing are named under **Also publish**. Those with a tick go out in the same step, and nothing goes out that is not named there.

Gesso looks at the page as visitors would get it. It names pictures without a description, links to pages that do not exist or are drafts, connections that no longer work, and references to items that are not published. A dead link of the menu or of the layout is named as such, because it is the same on every page. Something that would stop publishing is marked, and **Publish** waits until it is fixed. **See the finished page** opens the draft in a new tab, exactly as it will be written. Scripts, forms and embedded videos do not run there.

**Also publish** lists drafts that visitors would miss, each with what its own check says. What another ticked draft settles is left out. A draft is on the list but not ticked when somebody has to look at it first: it holds changes by others, waits for a review, or still says something a starter made up. It counts what that is: a phone number, opening hours, prices, texts and pictures. On the page you have open, **Show what they are** leads to each. Change it, or tick the page when it is right as it is. A shared part of the page, or of a post layout, with changes that are not online is on the list too. When it does not go out, the card that says “Published” names it with a link. The screens under **Design** do the same for the parts around every page. Colors that make a text hard to read are only checked on the page you have open.

If you change a phone number or a mail address that people can press, and another page still has the old one, **The same elsewhere** names those pages with a link to each. It does not hold you up.

## Web address and language

Set the **Web address of the site** under **Settings** before you publish for the first time, for example `https://www.example.com`. Canonical links, `sitemap.xml`, `robots.txt`, feeds and social cards need it. The server can set a default with `--site-url` or `GESSO_SITE_URL`, which the setting overrides. While there is no address, Gesso leaves out the canonical links and the sitemap. It never publishes `localhost`. The card after publishing and **Deploy now** remind you. If the address has no ending such as `.com`, Gesso asks before it saves it, because visitors could not find it.

**Language** sets the `lang` attribute of every page, and `dir="rtl"` for languages written from right to left.

## More than one language

An owner adds them under **Settings → Site → Other languages**. Each gets a folder in front of its addresses, such as `/pt-br/`, and the addresses of the main language stay as they are. While a site has one language, nothing of this is on any screen or in any file. If a page is at such an address already, for example a page about IT services at `/it/`, Gesso names it and asks first: it would count as a page in that language, and visitors and search engines are told so.

Then **Pages → Languages** lists what the site says, with where each translation stands:

| It says | It means |
| --- | --- |
| Not translated | There is no copy in this language. |
| 3 of 12 texts to translate | There is one, and some of it still says what the original says. |
| 2 texts changed | The original was changed after somebody translated it. The old words are still there. |
| Translated | Every text has its own words. |

**Translate** opens the original beside its translation, text by text. The first **Save as a draft** makes the copy: a page of its own with the blocks, pictures and design of the original, which you publish as any other. An empty text shows what the original says. The words that stand for an empty list are in it too, and those of blocks from add-ons. **Still right** is for a text whose original changed while the translation still fits. When the original gets other sections, or a new look, **Take over the layout** brings them over and keeps the texts. The same list is in the "…" menu of an open page or item.

With your own [AI key](@/ai.md), **Suggest texts with AI** fills in what is not translated or not current. The suggestions stand in the fields until you save them, and can be changed there.

The other parts of the site are in the same list:

- **Content types.** A list of posts shows those of the language of the page it is on. Items keep their fields, dates and references, and a reference leads to the item in the same language when there is one.
- **Shared parts and layouts.** A translated page takes the shared part and the layout in its language, or the original while there is no other.
- **Menu and footer.** The menu follows the main one, with the title of each translated page. Pages without a translation are left out. A translation can go online before its original, and its menu leads to it then. A language can have a menu of its own instead. The texts of the footer and of the button in the header are here too.
- **Forms.** Title, labels and choices in the words of the visitor. The button and what the form answers are in their language by themselves, as far as Gesso has it. Messages still reach you with the labels of the original form.

To let visitors change the language, turn on **Links to the other languages** under **Design → Menu and footer**, or put the block **Languages** on a page. Each link leads to the same page in that language, or to its home page while the page has no translation. Nobody is sent anywhere by their browser or their address.

For search engines, every version of a page names the others with `hreflang`, and `sitemap.xml` becomes a list with one file for each language. Each language has its own feeds and search file (`/pt-br/search.json`). Pages in a language written from right to left get `dir="rtl"`, and left and right change places in their design: spaces, borders, alignment and corners.

A language can be removed again once nothing is left in it that was translated: move those pages and items to the trash first. Pages that only have its folder in their address can stay. Gesso asks, because they count as pages in the main language then.

## Time zone

**Settings → Time zone** is the time zone of the site. Every date and time that visitors read is in it, and so are the days and times you plan. Wherever you plan something, Gesso names the zone. A new site gets the zone of the browser it was made in.

A site from before Gesso had this setting keeps UTC, so nothing on it changes by itself. Owners are asked once on the overview whether to use the zone of their browser. When you choose a zone, or another one, the pages that show a date are written again. The public API and feeds name exact moments, so they do not depend on it.

Dates that came with an [import](@/import.md) and were only a day at the old site stay that day in every time zone. An import from before Gesso kept that apart did not say so. Gesso then asks before the zone changes: it says how many of these dates visitors would read as another day, with an example, and you say whether they are days or exact times.

## Home page

The page with an empty slug is what visitors see at `/`. Choose another with **Make home page**, see [Editor](@/editor.md#name-and-address). If you unpublish it or move it to the trash, Gesso warns you and offers another published page for its place. Without one, `/` shows the name of the site with links to its published pages, and all other pages stay up.

## Close the site for a while

Under **Settings → Site → Close the site for a while**, an owner can switch two things on, together or each alone:

- **Nobody can change anything.** The site is read-only: the editor, its API and the AI refuse every change and say why. Connected apps go on reading, and hear the reason when they try to suggest, send or publish something. Nothing goes live by itself; what was planned waits, and old suggestions do not expire in that time. Forms on the site take no messages in that time, and say so. Owners can still sign in, make backups and switch it off. An import that is running stops where it is, and goes on when changes are possible again.
- **Visitors see a notice instead of the site.** Every page answers with status 503 and your notice, so search engines come back later and forget nothing. A copy at another host stays online: Gesso cannot close that.

Taking access away works on a read-only site too: owners can remove people, sign them out, withdraw invites and reset links, and disconnect apps, everybody can remove their own AI key, and a preview link can be withdrawn as long as its comments stay. An owner can also [delete everything](@/operations.md#delete-everything), for example after moving to another server. Owners can also [let support in](@/auth.md#access-for-support), who can then look and change nothing.

Everybody in the editor sees that it is on. On the server, `gesso switch` closes the site in the same way, beside this setting: the site is closed while one of the two is on. No owner can undo what was switched on the server, and `gesso switch --read-only off` does not open what an owner has closed. The command says so when that is the case. After it opened a site, work that waited goes on with the next request, or within half a minute.

## Export a folder

You can also write a separate folder:

```sh
gesso publish --out dist
```

`--out` is created if it is missing. If it already exists it must be empty or be a previous publish, and it must not overlap the data directory. One site in the database is enough. Several sites need `--site` (id or domain). `--base-url` (for example `https://example.com`) sets canonical URLs, `sitemap.xml`, and `robots.txt`. Without it, gesso uses the public address from **Settings**, then `GESSO_SITE_URL`, then the domain of the site. With none of these it leaves out canonical links and the sitemap. `--pretty` indents the HTML. `--data-dir` is the same flag as the server.

The folder contains one `index.html` per published page, inline CSS, `sitemap.xml`, `robots.txt`, `404.html`, used media, stored web fonts, `_headers` with the site's security policy, `_redirects` plus a small redirect page per old address when there are any, and `.br` and `.gz` copies of text files. `404.html` has the colors, fonts, header and footer of the site. Content type lists expand to published items. The design (colors, fonts, menu, header and footer) and enabled first-party extensions are applied at export. The HTML has no editor scripts. It has no scripts at all unless you turn on measurements or add an analytics service. Do not reverse-proxy the editor port as the public site. Serve `dist/` from a file host or CDN.

Every page marks its own content with one `<main>` landmark for screen readers. When the site has a header, the first press of the Tab key shows a link that skips it, in the language of the site.

To send the site to Cloudflare Pages, Cloudflare Workers, Netlify, S3/R2 or a webhook, use **Deploy** under **Settings**. See [Deploy](@/deploy.md#editor-deploys). Hosted forms and opt-in analytics POST to the running process, not to the static files.

## Google and sharing

Choose **Google and sharing** in the page editor, or open **Statistics → Google** and choose a page. Set a **Name in search results** to change the browser title without renaming the page. Leave it blank to use the page title. The name and description for sharing fall back to those for search. Provide an absolute public image URL for the social card. Gesso exports Open Graph and Twitter card metadata from these settings. The editor previews approximate how a link might appear. External images are represented by their hostname to keep the editor from contacting third parties.

Choose **Save** before leaving the panel. **Edit page** opens the page for publishing. Publish the draft to put the settings live. Saving these settings alone leaves the last published version intact.

## Items in search results

An item has its own title, description, image and indexing setting. For what you leave empty, Gesso takes the fields named in the settings of the content type, then the first text and the first picture of the item. Item pages carry a canonical link, Open Graph and Twitter tags, and structured data (`Article` and `BreadcrumbList`).

## Feeds

Turn on the feed in the settings of a content type to publish `/blog/feed.xml` (RSS) and `/blog/feed.json` with its newest items. The site needs a public address, and the content type an address and access through the public API. Every page links to the feeds so that readers find them. Items with **Keep this page out of search results** are left out. When the content type gets another address, the old addresses of its feeds lead to the new ones.

## Search file

**Settings → Publish a search file** writes `/search.json`, a compact list of the text of every page and item, for a search box that runs in the browser. It is off at first, and is there by itself while a published page has a **Search box**. Pages excluded from search, and content types kept out of the public API, are not in it.

`fields` names the columns: `{ "fields": ["url", "title", "section", "description", "text"], "language": "en", "pages": [["/blog/my-first-post/", "My first post", "Posts", "…", "…"]] }`.

## Canonicals and the sitemap

Leave **Original address** blank to use the page's public URL. The preview uses the site settings. If you override the origin with `--base-url`, check the final HTML using that origin. Enter an absolute HTTP or HTTPS URL to identify another preferred copy. Each export rebuilds `sitemap.xml` from the published snapshots, skipping pages that point to another canonical URL and pages marked **Keep this page out of search results**. The exclusion option emits `noindex,nofollow`. The page remains publicly accessible.

## Redirect old links

When you change the address of a published page and publish it again, the old address keeps working: it leads to the new one. The same goes for an item with an address of its own, and for all items when you change the address of their content type. Rename it several times and every old address goes straight to the current one. If a page takes an address that was a redirect, the page wins. In the trash a page or an item keeps its old addresses, but they lead nowhere. They work again once it is restored and published, except those that something else has taken since.

You can also enter up to 25 addresses under **Old web addresses** in **Google and sharing** of the destination page, one per line. For example, enter `/old-studio` to send visitors from `/old-studio/` to the current page. An old address may look different from the addresses Gesso makes, because it often comes from another system: `/2019/03/My_Post.html` and `/?p=12` are fine. It can be up to 512 characters long, with one query. If two match, the one with the query wins, then the same spelling, then the same words in other capitals. An old address never hides a page, a file of the site or a reserved name such as `/media`. Gesso says what is in the way.

Gesso itself answers with HTTP 301. An export and a deploy carry the same rules in `_redirects`, which Cloudflare Pages and Netlify apply, and a script-free HTML refresh with a link in each old folder for every other host. If you want a real 301 there, configure the server or CDN. Hosts cannot tell queries apart, so an address such as `/?p=12` works only where Gesso itself serves the site. The publish panel names the old addresses that a connected host cannot forward. Verify the deployed response with `curl -I https://example.com/old-studio/`. To remove a redirect, delete the address and publish the destination again.
