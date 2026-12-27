+++
title = "Layouts and lists of posts"
description = "Design one page for all posts, and show a list of them anywhere."
weight = 74
[extra]
picture = "The layout of a post, with its title and picture connected to fields"
caption = "The bar above the page says which post you see it with."
group = "The look"
+++

1. **Open Design, then Layouts**
   Choose the layout of your posts, or **Set up the post layout** if there is none.
2. **Design it like a page**
   Select a block and choose **Show a field** beside its text, picture or link. It then shows that field of each post.

<!-- picture -->

3. **Look at it with another post**
   The bar above the page changes which one you see.
4. **Publish it**
   Every post has the new look at once.

## Show a list on a page

1. In **Build**, choose **Add → List of posts**.
2. In **Design**, pick the **Content type**. The list fills with its published items, exactly as visitors will see them, in cards that show the fields you have.
3. Try **Cards**, **Rows**, **Pictures** or **Links** under **Start from a layout**. Each replaces the blocks in the list.
4. Adjust the settings:

| Setting | |
| --- | --- |
| **Order** | Up to three fields. Without one, the order set for the content type, or the newest first. Of items that went live together, the one made last comes first. |
| **Only items where** | Up to five filters. An item has to match all of them. |
| **Show**, **Skip first** | How many items, up to 1,000, and how many to leave out first. |
| **Split over several pages** | Twelve on each page, or another number. One list on a page can do this. |
| **Only the items next to the one on this page** | For "More to read" in the layout of a content type: with the newest first, the items that went live just before the one a visitor reads, and where there are too few, those just after it. A new item then changes no other page, which keeps publishing quick on a large site. |
| **If empty** | What visitors read when nothing fits. Without it they see nothing. |
| **Then hide the section around it too** | Visitors do not see the heading of an empty list either. The canvas still shows the section and says so. The starters use it. |

You design the first item; the others repeat it. To add another field, select a block in the item and add a heading, paragraph, image, link or button beside it. Draft items are not shown. Once the page is published, publishing or changing an item updates the list on the live site.

In a template, a filter can use **The post on this page**: "is not" lists the other posts, and on the page of an author "Author is" lists what they wrote. A list can also go through one field with several values, such as the tags or pictures of the item.

## If it went wrong

- **A place in the layout stays empty.** The post has nothing in that field. Visitors do not see the block then, only the editor keeps its place.
- **The list is empty for visitors.** The posts are drafts.
- **You see another post than you expected.** The list has a filter. Look at its settings.

## Layouts

One layout gives every item of a content type its page.

1. Choose **Set up the post layout** in the **⋯** menu of the list of posts, or under **Design → Layouts**. Until then your posts use a built-in layout. The button names your items by the singular name of the content type.
2. Confirm the **address**. With `blog`, a post is at `/blog/my-first-post/`.
3. Gesso opens a layout made from your fields: title, summary, author, date, picture and text, each connected already. Move, style, add and remove blocks like on any page.
4. **Publish**. From then on visitors get every published item in this layout.

The bar above the canvas says which item the layout is shown with. Choose another, drafts included, or step through them with **‹** and **›**. **Long**, **Short** and **Empty** fill the same item with extreme values, so you see whether the layout holds. **Real** goes back. None of this changes the item. To change its words, choose **Edit post**.

A layout has no address, menu entry or SEO of its own. History, comments, review and scheduling work as for pages. **Duplicate** under **Layouts** copies a layout. A content type uses one at a time.

## What can be connected

In a layout or a list, a block can show a field in place of its own words. Select the block and choose the plug beside a setting in **Design**, or the plug on the canvas. The menu lists the fields that fit, each with its value in the item you see:

| Block | What can be connected |
| --- | --- |
| Heading, text | The words. Formatted text, dates and numbers too. |
| Image | The picture and its description. Without one, the description comes from the library. |
| Link, button | The label and the address, for example the page of the item. |
| Embed | The address of the video or map. |

Besides the fields of the item there are its address, author and dates, and the fields of an item that it refers to, such as the job title of an author. **Format** sets how a date or a number is written, in the language of the site.

**×** disconnects a block and keeps what it shows now, so you can go on from there. A block whose field is empty is left out of the published page. The canvas keeps its place.

When a field or a content type is gone, the layer has a red mark. Point at it, or select the block, to read what is wrong.
