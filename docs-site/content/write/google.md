+++
title = "Google and sharing"
description = "Choose what stands in search results, and the picture that appears when somebody shares the page."
weight = 19
[extra]
picture = "The settings for search results and sharing, with an example of both"
caption = "The examples are close to what search engines and chat apps show, not exact."
group = "Publishing"
+++

1. **Open the page and choose Menu, then Google and sharing**
   For a post it is at the side, below the text.
2. **Write a name and a short description**
   Leave the name empty to use the title of the page.

<!-- picture -->

3. **Choose Save, then Publish**
   Search engines read the page again when they come by. That can take days, and Gesso cannot speed it up.

## Fields

| Field | Stored as | Limits |
| --- | --- | --- |
| Name in search results | `title` | Optional. Empty uses the page title. Max 160 characters. |
| Short description | `description` | Max 500 characters. Emitted as `<meta name="description">`. |
| Original address | `canonical` | Absolute `http://` or `https://`, no credentials, no fragment. Empty uses the public page URL. |
| Keep this page out of search results | `noindex` | Emits `noindex,nofollow`. The page stays reachable. |
| Name / Description when shared | `social_title`, `social_description` | Fall back to the search fields. A page without a description shares the beginning of its first text. |
| Picture when shared | `social_image` | Absolute HTTP(S) URL. Empty uses the first large picture of the page. |

## Check all pages

**Statistics → Google** checks titles and slugs, including drafts, and lists the pages with something to mend. On a site with more than 200 pages, type part of a title or an address under **Inspect page** to find any other. Open a page for a five-point checklist (title length, uniqueness, URL, main heading, image descriptions). **Recheck page** after you save. Decorative pictures can do without a description.

## If it went wrong

- **The page is not in search results.** Check that it is online, that **Keep this page out of search results** is off, and that the site has a [web address](@/run/site-settings.md).
- **The old text is still there.** Search engines keep a copy until they come again.
- **Two addresses show the same page.** Enter the better one as **Original address**.

## What Gesso writes by itself

Every page tells chat apps and social networks its name, description, address and picture (Open Graph and Twitter tags). For what you leave empty, a page takes its title, its first text and its first picture that is at least 300 pixels wide. Pictures in lists belong to other pages and are not used.

The front page also says what kind of business this is, for the box beside the search results (`LocalBusiness`, `Restaurant` or `Organization`): the name of the site with the address, phone number, mail address and opening hours from [your own details](@/write/details.md). A detail is told once a page shows it to visitors. Hours are left out when Gesso cannot read the days and times in them for certain.

A page that went online with an older version starts with this when you publish it again: see the [notes for upgrading](@/run/update.md#what-pages-tell-about-themselves).

An item has its own title, description, image and indexing setting. For what you leave empty, Gesso takes the fields named in the settings of the content type, then the first text and the first picture of the item. Item pages carry a canonical link, Open Graph and Twitter tags, and structured data (`Article` and `BreadcrumbList`).

Leave **Original address** blank to use the page's public URL. The preview uses the site settings. If you override the origin with `--base-url`, check the final HTML using that origin. Enter an absolute HTTP or HTTPS URL to identify another preferred copy. Each export rebuilds `sitemap.xml` from the published snapshots, skipping pages that point to another canonical URL and pages marked **Keep this page out of search results**. The exclusion option emits `noindex,nofollow`. The page remains publicly accessible.

Every publish brings `sitemap.xml` up to date with the **published** pages and items. Those with `noindex` or a canonical that points at another URL are left out, and so are the later pages of a list. A site with very many pages gets an index with several sitemaps. `robots.txt` points at that sitemap.
