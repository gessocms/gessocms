+++
title = "Content types and fields"
description = "For everything that has the same form many times: posts, products, events, people."
weight = 75
[extra]
picture = "The fields of a content type, with their kinds and their order"
caption = "The kind of a field says what can be entered."
group = "The structure"
+++

1. **Open Design, then Content types, and choose New content type**
2. **Start from a template, or from nothing**
   **Also make the pages visitors see** gives you a layout and a page with the list.
3. **Add the fields**
   Choose **Edit fields** in the **⋯** menu.

<!-- picture -->

4. **Write the first entry**
   It is in the menu now, under the name you gave.

## If it went wrong

- **A field cannot get another kind.** Some values do not fit. Gesso shows which ones before anything is lost.
- **Entries have no page of their own.** The content type has no address. Set one in its settings.
- **You deleted a field.** Its values are gone from the entries. An older version of each entry still has them in its **History**.

## Templates

In the API and in exports a content type is called a `collection`. Choose **New content type** and start from a ready-made one or from your own idea:

| Template | Holds |
| --- | --- |
| Posts | Articles with a picture, an author and tags |
| Authors, Tags | What posts point to |
| Projects | Work to show, with pictures and a client |
| Products | A price, pictures and what is in stock |
| Events | A start, an end and a place |
| Team | People with a role and a picture |
| FAQ | Questions and answers |

Posts offers to add Authors and Tags at the same time. Give the content type a name, and say what one item is called: buttons then read **New post** instead of **New item**. Everything it brings can be changed later.

**Also make the pages visitors see** is on for templates whose items have a page, such as Posts and Products. It makes a design for one item and a page that lists them all, for posts at `/blog/`. You do not have to open either: the list goes online together with the first item you publish. Without it, items use a built-in layout, and you can [design their page](@/build/layouts.md#layouts) later.

The same templates are under **Settings → Add-ons → Content types**.

## Fields

Open **Fields** in the **⋯** menu of a content type. A field has a kind, a name, and rules such as the longest text or the lowest number.

| Kind | For |
| --- | --- |
| Short text, Long text | A line, or a few sentences |
| Article text | The [writing editor](@/write/writing.md#what-you-can-do), with headings, pictures and tables |
| Image, Gallery, File | Files from the media library |
| Date, Date and time | A day, or a moment with its time zone |
| Number, Yes or no, Choice | Amounts, switches, one or more from a list |
| Reference, References | One or several items of a content type, such as an author or tags |
| Link, Email address, Color | Checked while you type |
| Repeating rows | A list whose rows have fields of their own, such as ingredients |
| Data | JSON, for developers |

- **Order.** Drag a field by its handle, or focus the handle and press an arrow key. The writing screen shows fields in this order.
- **Needed to publish.** A draft can be saved without it. Publishing asks for it.
- **Another name or key.** Values stay, and pages that show the field follow.
- **Another kind.** Values are converted. When some cannot be, Gesso shows how many and which before anything happens.
- **Delete.** Says how many items lose a value. It cannot be undone.

Only people who may change the schema see these buttons. See [Who may do what](@/run/roles.md#all-rights).

## Settings

- **Names**, a description, and the field that names an item.
- **Pages.** Whether every item has a page of its own, and at which address: posts under `blog` are at `/blog/its-name/`. When you change the address of live items, the old one leads to the new one. The **layout** is the design of the page of one item. Without one, the pages use a built-in layout.
- **Usual order** for lists, feeds and programs.
- **Google and sharing.** The fields that give the name in search results, the description and the shared picture when an item does not set its own.
- **Feed and API.** Whether there is an RSS feed, which is there before the first item is unless the site [asks for approval](@/run/approval.md#what-needs-an-approval), and whether published items can be read with the [public API](@/build/content-api.md).

## Delete one

**Delete** in the **⋯** menu of a content type deletes all its items for good. Gesso says how many there are, and how many of them are live, before it does. A content type that a page, the header, a shared part or another content type still uses cannot be deleted. The message names the places.

## Pages for the entries

A content type with an **address** gives every published item a page: a post of a content type at `blog` is at `/blog/my-first-post/`. The layout of the content type lays it out. Until you publish one, Gesso uses a plain layout with the title, the picture and all fields that hold something.

A list on a page or template can be split over several pages. The first keeps the address of the page, the next are `/blog/page/2/` and so on, with links between them that work with a keyboard and a screen reader. With the newest first, the pages behind the first are counted from the oldest item, so an item stays on its page when you add others: `/blog/page/2/` has the oldest ones. On a template, a filter with the current item makes pages such as "all posts by this author".

When you publish an item, Gesso renders its page and everything that shows it: lists, pages of items that refer to it, feeds and the sitemap. Unpublishing takes all of that away again. The sample items of a new site are drafts: they stay offline until you publish them, or a page that lists them.

A site can have thousands of long articles. Beyond 16 MB, their text waits in a temporary file next to the public directory while the site is updated, so memory use does not grow with what you have written.

## Feeds and a search file

Turn on the feed in the settings of a content type to publish `/blog/feed.xml` (RSS) and `/blog/feed.json` with its newest items. The site needs a public address, and the content type an address and access through the public API. Every page links to the feeds so that readers find them. Items with **Keep this page out of search results** are left out. When the content type gets another address, the old addresses of its feeds lead to the new ones.

**Settings → Connections → Content API → Publish a search file** writes `/search.json`, a compact list of every page and item with the first 1,000 characters of its text, for a search box that you make yourself. On a site with more than 1,000 pages each text is shorter, so that the file stays at about 1 MB. It is off at first. The block **Search box** does not need it: it has files of its own with every word of every page, and a browser loads only the few that a question needs. Pages excluded from search, and content types kept out of the public API, are not in it.

`fields` names the columns: `{ "fields": ["url", "title", "section", "description", "text"], "language": "en", "pages": [["/blog/my-first-post/", "My first post", "Posts", "…", "…"]] }`.
