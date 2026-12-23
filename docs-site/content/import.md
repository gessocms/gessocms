+++
title = "Import"
description = "Move a site from WordPress, Ghost, Webflow, a static site generator, web pages, a spreadsheet or a feed, and take it back if it is not right."
+++

**Import** in the sidebar moves an old site to Gesso. You choose a file, look at what it would make, change what you do not like, and start. Nothing changes on your site before that. On a new server, give your site a name and choose **import your content** below it.

You need to be an owner or an editor. If you may not publish, or the site asks for [approval](@/governance.md), everything comes in as drafts.

## Get the file

| From | What to do |
| --- | --- |
| WordPress | **Tools → Export → All content**. You get an `.xml` file. |
| Ghost | **Settings → Import/Export → Export content**. You get a `.json` file. |
| Webflow | **Export** in each CMS collection gives a `.csv`. For the pages, export the code as a `.zip`. |
| Hugo, Jekyll, Astro, Eleventy | Pack the folder with the Markdown files and pictures into a `.zip`. |
| Web pages | Pack the folder with the `.html` files, styles and pictures into a `.zip`. It does not matter if they all sit in one folder inside it. |
| A spreadsheet or a script | `.csv` with the names of the columns in the first row, or `.json` with a list of objects. |
| A feed | Enter the address of the site or of its RSS or Atom feed. Feeds usually hold only the newest posts. |

Files can have up to 512 MB. **Leave the old site online until the import is done.** Most exports only name the pictures, and Gesso fetches them from there.

## Look at the plan

- **What visitors see.** Publish what was public, or bring everything in as drafts. Drafts, private and password-protected posts are never published. The start page of the old site can become your home page.
- **Collections.** WordPress posts become a collection called **Posts**, with categories, tags and authors as collections of their own that the posts point at. Each can go into a new collection, into one you have, or be left out. Open **Fields** to see an example of each value and choose where it goes. Fields of another type are not offered.
- **Layouts.** For new collections, Gesso makes the page of an entry and a page that lists them, so that the blog is there at once. Design them afterwards like any page.
- **Pages** become pages.
- **Addresses in use.** An address your site uses already is not taken away. Import those entries under a free address, or leave them out.
- **Pictures and files** go into the media library with their alt text. Only the hosts you tick are asked.
- **Writers** keep their names. Choose the account of somebody who works here, and the entries belong to them.
- **Old addresses** such as `/2024/03/my-post/` lead to the new page. Some cannot, such as `/?p=12`: the plan lists them, so that a server in front of the site can redirect them.
- **What does not come along** lists shortcodes, blocks, settings of plugins and themes, comments and menus, with the posts they are in. Build menus again under **Navigation**; their links are listed with the new addresses.

Dates stay as they were. Links between the pages of the old site lead to their new addresses.

## While it runs

You can close the page, and stop the server: the import goes on where it was. If the server breaks off by itself, the import is tried once more and then waits for you. **Stop** keeps what is done, and **Go on** continues. If the old site does not answer, the import waits. Go on when it is back, or go on without the missing files.

When it is done, the report has links to everything that was made, what could not be imported, and why.

## Take it back

**Take this import back** deletes everything the import made: entries, pages, collections, redirects, and files nothing else uses. The old home page returns. What was there before stays.

Work is never thrown away with it. If somebody has edited an imported entry, added one to an imported collection or linked to one, nothing is deleted, and you see what it is about. Taking back needs the right to delete.

## Good to know

- Importing the same export twice makes copies, unless you choose to leave out addresses in use. Categories, tags and authors that exist are used again.
- A file you uploaded but did not start is removed after 30 days. After an import only its report stays.
- An upload that waits is not part of a [backup](@/operations.md#backups). What was imported is.
- Gesso fetches files only from public addresses, never from your own network.
