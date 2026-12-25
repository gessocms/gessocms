+++
title = "Import"
description = "Move a site from WordPress, Ghost, Webflow, a static site generator, web pages, a spreadsheet or a feed, and take it back if it is not right."
+++

**Settings → Import** moves an old site to Gesso. You choose a file, look at what it would make, change what you do not like, and start. Nothing changes on your site before that. On a new server, give your site a name and choose **import your content** below it.

You need to be an owner or an editor. If you may not publish, or the site asks for [approval](@/governance.md), everything comes in as drafts.

## Get the file

| From | What to do |
| --- | --- |
| WordPress | **Tools → Export → All content**. You get an `.xml` file. |
| Ghost | **Settings → Import/Export → Export content**. You get a `.json` file. |
| Webflow | **Export** in each CMS content type gives a `.csv`. For the pages, export the code as a `.zip`. |
| Hugo, Jekyll, Astro, Eleventy | Pack the folder with the Markdown files and pictures into a `.zip`. |
| Web pages | Pack the folder with the `.html` files, styles and pictures into a `.zip`. It does not matter if they all sit in one folder inside it. |
| A site that an AI made | Ask for finished HTML pages and pack them as above. See [Pages from an AI builder](#pages-from-an-ai-builder). |
| A spreadsheet or a script | `.csv` with the names of the columns in the first row, or `.json` with a list of objects. |
| A feed | Enter the address of the site or of its RSS or Atom feed. Feeds usually hold only the newest posts. |

Files can have up to 512 MB. **Leave the old site online until the import is done.** Most exports only name the pictures, and Gesso fetches them from there.

## Look at the plan

- **What visitors see.** Publish what was public, or bring everything in as drafts. Drafts, private and password-protected posts are never published. The start page of the old site can become your home page. Items that were waiting for their day go online on that day, if you like.
- **Menu.** A site without a menu gets a header with the menu of the old site, a footer, and colors that go with them. When the export has no menu, Gesso makes one that leads to the lists and pages. If your site has a menu, you choose whether the old one takes its place.
- **Here already.** Items of an earlier import are found again, also when you have edited or renamed them since, and left out. So a newer export of the same site brings only what is new. You can import them once more as copies.
- **What stays at the old site** names comments, forms, custom fields of pages and what plugins showed, before you start.
- **Content types.** WordPress posts become a content type called **Posts**, with categories, tags and authors as content types of their own that the posts point at. Each can go into a new content type, into one you have, or be left out. Open **Fields** to see an example of each value and choose where it goes. Fields of another type are not offered. A new content type takes the name you give it, and the name of one item.
- **Spreadsheets.** Gesso suggests the type of each column: text, a number, a date, yes or no, a link and so on. Choose another one next to the column, for example **Number** for prices such as `49,50`. Values that do not fit are counted there and left out. A column with a date can be the **Day of publication**. A file rarely says whether its rows were public, so they come in as drafts, unless you tick that they were. A row without a title gets a name such as “Item line 4” and stays a draft either way. The plan and the report name each of them under **Without a title**.
- **Layouts.** For new content types, Gesso makes a layout for the items, and a page that lists the posts, so that the blog is there at once. Design them afterwards like any page.
- **Pages** become pages.
- **Addresses in use.** An address your site uses already is not taken away. Import those items under a free address, or leave them out. Only a draft of yours that was never public makes room.
- **Pictures and files** go into the media library with their descriptions. Only the hosts you tick are asked. Videos and audio files that the old site played itself play in the text again, and files it offered for download stay links to the file. A video that no browser plays becomes a link too.
- **Writers** keep the names that the export gives them. Webflow names them by the last part of their address, such as `mara-lind`. Choose the account of somebody who works here, and the items belong to them.
- **Old addresses** such as `/2024/03/my-post/` lead to the new page. Some cannot, such as `/?p=12`: the plan lists them, so that a server in front of the site can redirect them. A Webflow export holds no old addresses. A spreadsheet or JSON file holds them if it has a column `permalink`, `path` or `aliases`. Without them nothing is redirected. If the old site had its posts at `/blog/`, change the address of the new content type to `blog` after the import, and links such as `/blog/my-post/` work again.
- **What does not come along** lists shortcodes, blocks, settings of plugins and themes and comments, with the posts they are in. Other menus of the old site are listed with their new addresses, in case you want to build them under **Design → Menu and footer**.

Dates stay as they were. Links between the pages of the old site lead to their new addresses.

## While it runs

You can close the page, and stop the server: the import goes on where it was. If the server breaks off by itself, the import is tried once more and then waits for you. **Stop** keeps what is done, with everything that is online by then on the site, and **Go on** continues. If the old site does not answer, the import waits. Go on when it is back, or go on without the missing files: then nobody waits for that server again, and the report names what is missing. If somebody chose another menu or start page in the meantime, that one stays, and the report says so.

When it is done, the report has links to everything that was made, what could not be imported, and why.

## What to do next

The report starts with what is left to do, each with its button:

- **The public address.** Without it there are no feeds, no sitemap and no previews of shared links. If the site takes the place of the old one, keep the address that is suggested.
- **Missing files.** **Try again** asks the old site once more and puts the files where they belong. Files of the export itself that Gesso cannot use are listed with the reason. Text you have changed since stays as it is, and so does what is with somebody for review.
- **Pages that nobody sees yet.** When items are online but the page that lists them, or your start page, is still a draft, the report names that page. Look at it, then **Publish it**. If it leads on to other drafts, Gesso asks whether they go out with it.
- **Drafts.** If you brought everything in as drafts, **Publish** puts online what was public at the old site, with its old dates. What was planned there goes online on its day. An item that a colleague has changed since stays a draft, and the report names it. You can also publish items one by one or many at a time from their list: they keep the date of the old site either way.
- **Planned items** are in the calendar.
- **The menu** opens in **Design → Menu and footer**.

Readers of the old feed at `/feed/` are led to the new one, also when the posts went into a content type you had already, as long as that has a feed. That stays so after you give the content type another address.

## Take it back

**Take this import back** deletes everything the import made: items, pages, content types, redirects, the menu, and files nothing else uses. The old home page, the old menu and drafts that made room return. What was there before stays.

Work is never thrown away with it. Nothing is deleted, and you see what it is about, when somebody has done one of these since the import:

- edited an imported item or page
- published or scheduled one by hand
- commented on one, or sent it for review
- added an item to an imported content type, or linked to an imported item

Move what you do not need to the trash, or take it off the site, and try again. What people wrote on stays in the trash, together with its content type, until an owner deletes it for good.

Taking back needs the right to delete. When visitors see something of the import, it also needs the right to publish, and the approval if your site [asks for one](@/governance.md#require-approval-before-publishing). **Go on** after a stop asks for the same again.

## Good to know

- Up to ten imports of a site can wait at a time. **Delete** in the list of your imports makes room. Files that could not be read do not count.
- A file you uploaded but did not start is removed after 30 days. After an import only its report stays, unless files are missing or drafts wait: then the export is kept for 30 days.
- An upload that waits is not part of a [backup](@/operations.md#backups). What was imported is.
- Gesso fetches files only from public addresses, never from your own network.

## Pages from an AI builder

Export the site as HTML, with its styles and pictures, and pack the folder into a `.zip`. A single `.html` file from a chat is enough too, in a `.zip` of its own.

Gesso works out what each block looks like on a computer, a tablet and a phone, from the styles in the archive, and turns the page into blocks that you can edit. That includes variables, nested and layered rules, and pages that load Tailwind CSS with a script: the names of the classes are read, the script is not run. Questions that open, tables, lists, known icons, buttons and pictures behind a section get blocks of their own.

What needs another look afterwards:

- **Empty pages.** Some builders export a page that is empty until a program writes it in the browser. The import refuses it and says so. Ask the builder for finished HTML pages, or open the site, save the page with your browser and import that file.
- **Forms.** A form becomes a form block that is empty. Choose one of your forms for it; until then visitors do not see it.
- **The menu on phones.** If a script opened it, the button is left out and the links stay hidden on phones. The header of your site has a [menu](@/editor.md) of its own.
- **Movement.** Animations, sliders and effects while scrolling are gone. What they would have shown at the end is there.
- **Drawings and fonts.** A drawing in the code that is none of the icons in Gesso is left out, and so are fonts from other servers. Letters filled with a gradient get one color.
- **Exact places.** Something that is moved with `transform` stands where it would without it.

The report of the import lists what was left out on each page.
