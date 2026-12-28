+++
title = "Move from Ghost"
description = "Take the export of Ghost, look at the plan and import posts, pages, tags and authors."
weight = 36
[extra]
picture = "The plan of an import from Ghost"
caption = "Drafts of Ghost stay drafts here."
group = "Move to Gesso"
+++

Leave the old site online until you are done. The export only names the pictures, and Gesso fetches them from there. If you have the pictures, you can pack them with the export instead: see [Pictures in the same file](@/run/import.md#pictures-in-the-same-file).

1. **Get the export from Ghost**
   Choose **Settings**, **Import/Export**, **Export content**. You get a file that ends in `.json`.
2. **Open Settings, then Import**
   On a new Gesso, name the site and choose **import your content** below it. Choose the file.
3. **Look at the plan, then choose Start the import**

<!-- picture -->

4. **Compare old and new**
   **Compare** in the report shows a page of the old site beside the new one.
5. **Do what the report asks for, and let the name of your site lead to Gesso**

Tried with files that have the form of a Ghost export, not with the export of every version.

## What comes along

| Comes along | Does not |
| --- | --- |
| Posts, pages, tags, authors, dates | Members, their subscriptions and payments |
| Pictures and descriptions | Newsletters, and the mails that were sent |
| Old addresses, and readers of the old feed | Comments of members |
| | The theme |

Gesso has no members, paid subscriptions or newsletters. If you live on those, stay with Ghost, or keep them there. See [Gesso and Ghost](@/run/gesso-and-ghost.md).

## If it went wrong

- **Take this import back** in the report removes everything it made.
- **Pictures are missing:** the old site did not answer. Choose **Try again** in the report.
- **A post looks bare:** galleries, callouts, toggles and buttons come in as such, and can be edited in the post. The report names every card that was left out, such as a call to sign up, and every one that became something else, such as a product that is a heading, a text and a button now.

Everything else is in [All about importing](@/run/import.md).
