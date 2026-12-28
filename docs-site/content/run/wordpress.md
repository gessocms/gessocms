+++
title = "Move from WordPress"
description = "Take the export of your site, look at the plan, import it, and compare old and new page by page."
weight = 28
[extra]
picture = "The plan of an import from WordPress: what becomes posts, pages, menu and forms"
caption = "Nothing has changed on your site yet."
group = "Every site"
+++

Leave the old site online until you are done. Gesso fetches the pictures from there, and changes nothing on it. If the old site is gone and you have its `uploads` folder, see [Pictures in the same file](@/run/import.md#pictures-in-the-same-file).

1. **Get the export from WordPress**
   In its dashboard choose **Tools**, **Export**, **All content**. You get a file that ends in `.xml`.
2. **Open Settings, then Import**
   On a new Gesso, name the site and choose **import your content** below it. Choose the file.
3. **Look at the plan**
   It says what becomes a post, a page or a form, and what stays at the old site. Change what you do not like.

<!-- picture -->

4. **Choose Start the import**
   You can close the page. It goes on by itself.
5. **Compare old and new**
   The report lists pages with something missing first. **Compare** shows the lines of the old page beside the new one.
6. **Do what the report asks for**
   Set the public address, fetch missing pictures again, and publish the pages that nobody sees yet.
7. **Let the name of your site lead to Gesso**
   Do it when you are content. Old addresses such as `/2024/03/my-post/` lead to the new pages.

Tried with exports that have the form of WordPress 6 and with a WordPress on the same computer, not with every theme and plugin.

## What comes along

| Comes along | Does not |
| --- | --- |
| Posts, pages, categories, tags, authors, dates | Comments |
| Pictures and files, with their descriptions | Visitors' accounts and passwords |
| The menu, old addresses, colors of the theme when the export has them | The theme and its program code |
| Titles and descriptions of Yoast SEO and Rank Math | Shops, bookings and memberships of plugins |
| Forms of Contact Form 7, WPForms and Gravity Forms | Messages that people sent through them |

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away, and what was there before stays.
- **Pictures are missing.** The old site did not answer. **Try again** in the report asks it once more. Or import again with the [pictures in the same file](@/run/import.md#pictures-in-the-same-file).
- **You cannot get into the dashboard.** Choose **From an address** and enter the address of the site. Gesso then reads what any visitor can read, which is less.
- **A page looks different.** Parts of page builders without a counterpart are listed in the report, with their words where they had any.

## Page builders

In posts, galleries, buttons and the Details block come in as such and can be edited in the text.

Pages made with the block editor (Gutenberg), Elementor, Divi, WPBakery and Bricks come in as sections with headings, texts, pictures, buttons, columns, fold-out questions, tabs, lists, quotes and forms. Each of them can be edited here like any other. What has no counterpart, such as a countdown or a slider that moves by itself, is listed in the report. Its words and pictures stay where it had any.

- **Custom fields** of Advanced Custom Fields become fields of the content type, rows of a repeater included. Fields of a page become blocks on that page, and layouts of flexible content become its sections.
- **Yoast SEO and Rank Math**: titles, descriptions and pages that search engines should leave out come along. Redirects have an export of their own in both, and in the plugin Redirection: put the `.csv` into a `.zip` together with the `.xml`. Rules with patterns are counted and left out.
- **Gravity Forms** has an export of its own too (**Forms → Import/Export**). Put the `.json` into the same `.zip`. The same goes for the `theme.json` of a block theme, which holds its colors.
- **Scripts** are never taken over.

From an address, Gesso sees the finished page and not what the builder knows about it. The block editor can still be read from that. Pages of the other builders come in as texts and pictures below each other, so prefer the export. An address also gives no menus, because WordPress shows those only to people who sign in.

The other choices in the plan, what happens while it runs, and how to take it back are in [All about importing](@/run/import.md). Should you move at all? See [Gesso and WordPress](@/run/gesso-and-wordpress.md).
