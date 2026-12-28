+++
title = "Move from Wix"
description = "Wix has no export of a whole site. What you can take: blog posts from the feed, lists as CSV, and pages by hand."
weight = 37
[extra]
group = "Move to Gesso"
+++

We know of no way to get a whole site out of Wix as a file. You can take the texts and pictures along, piece by piece. Leave the old site online until you are done.

1. **Take the posts of the blog**
   Open **Settings**, then **Import**, and enter the address of the feed under **From an address**. It is the address of your site with `/blog-feed.xml` behind it.
2. **Look at the plan, then choose Start the import**
   Compare the number of posts with your blog. A feed often has only the newest.
3. **Take the lists that you keep in the CMS of Wix**
   In Wix, open **CMS**, choose a collection, and there **More actions**, **Export to CSV**. Import that file the same way.
4. **Build the pages again**
   Start with a site that comes with Gesso, add [sections](@/write/sections.md), and copy the words from the old pages. For a site with ten pages that is faster than to repair an import.
5. **Let the name of your site lead to Gesso**
   If your name is registered at Wix, change where it leads there.

We tried this with a feed and a table that have this form, not with a real Wix site.

## Pictures in a table from Wix

A picture stands in the `.csv` as `wix:image://v1/…`, which only Wix understands. This makes web addresses of them, which Gesso can fetch:

<!-- file: products.csv -->
```csv
Title,Price,Photo
Oak table,480,"wix:image://v1/a1b2c3_0f9e8d7c6b5a~mv2.jpg/oak.jpg#originWidth=2000&originHeight=1500"
```

```sh
sed -E 's#wix:image://v1/([^/"]+)/[^",]*#https://static.wixstatic.com/media/\1#g' products.csv > new-products.csv
```

## What comes along

| Comes along | Does not |
| --- | --- |
| Posts that are in the feed, with date and picture | Older posts that are not in it |
| Lists of the CMS, with a field for each column | Pages, menus, colors and fonts |
| Pictures in those posts and lists | Shop, bookings, members, forms and their answers |

- **Older posts.** Open each one, copy its text and paste it into a new post here. Headings, lists and links stay.
- **Pictures of pages.** Download them in the **Media Manager** of Wix, and drop them into **Media** here.
- **Old addresses.** Posts were at `/post/their-name`. When you change the address of the content type to `post` after the import, these links work again.

## If it went wrong

- **The feed is not found.** Not every blog has one at that address. Look for `rss` in the source of the page of your blog.
- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.

Everything else is in [All about importing](@/run/import.md).
