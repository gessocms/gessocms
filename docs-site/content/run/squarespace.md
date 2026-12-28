+++
title = "Move from Squarespace"
description = "Take the export that Squarespace makes for WordPress, and import pages and posts from it."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave the old site online until you are done. The export only names the pictures, and Gesso fetches them from there.

1. **Get the export from Squarespace**
   Choose **Settings**, **Import & Export Content**, **Export**, and there **WordPress**. If you have several blogs, choose one of them. You get a file that ends in `.xml`.
2. **Open Settings, then Import, and choose the file**
   On a new Gesso, name the site and choose **import your content** below it. Gesso takes it for an export of WordPress, which is right: Squarespace writes it in that form.
3. **Look at the plan, then choose Start the import**
4. **Compare old and new**
   **Compare** in the report shows a page of the old site beside the new one.
5. **Do what the report asks for, and let the name of your site lead to Gesso**
   If your name is registered at Squarespace, change where it leads there.

We tried this with files that have this form, not with an export of a real Squarespace site.

## What comes along

Squarespace decides what is in the file, and as far as we know it leaves out a good part:

| Comes along | Does not |
| --- | --- |
| Pages with texts and pictures | Pages for shops, albums, events and portfolios |
| One blog with its posts, categories, tags and dates | A second blog, and drafts |
| Words of a page in the order they had | Comments, and audio, video and product blocks |
| | Colors, fonts and the layout: texts come in below each other |

- **The look.** Start with a site that comes with Gesso, and put your texts into its [sections](@/write/sections.md).
- **Products.** The export of the shop is a `.csv`. Gesso reads it as a list of [items](@/build/content-types.md) with names, prices and pictures. It has no shop: nobody can pay.
- **A second blog.** Enter the address of its feed under **From an address**. That is the address of the blog with `?format=rss` behind it, and it has the newest posts.

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old site did not answer, or is closed already. Open it again and choose **Try again**.
- **The home page looks bare.** It was made of blocks that the export does not have. Build it from [sections](@/write/sections.md), and copy the words from the old one.

Everything else is in [All about importing](@/run/import.md).
