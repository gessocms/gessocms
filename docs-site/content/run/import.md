+++
title = "All about importing"
description = "From Webflow, Markdown, web pages, a spreadsheet, an AI builder or a feed. What the plan asks, and how to take it back."
weight = 37
[extra]
picture = "The report of an import, with what is left to do"
caption = "The report starts with what is left to do."
group = "Move to Gesso"
+++

1. **Get the file**
   The table below says how for each system.
2. **Open Settings, then Import, and choose it**
3. **Look at the plan, then choose Start the import**
4. **Read the report**

<!-- picture -->

You have to be an owner or an editor. If you may not publish, or the site asks for [approval](@/run/approval.md), everything comes in as drafts.

## Get the file

| From | What to do |
| --- | --- |
| WordPress | **Tools → Export → All content**. You get an `.xml` file. See [Page builders](@/run/wordpress.md#page-builders). |
| WordPress, without a way into its dashboard | Enter the address of the site under **From an address**. Gesso reads what any visitor can read. |
| Several locations, each with a website | Export every site and pack the `.xml` files into one `.zip`. See [Many locations](#many-locations). |
| Ghost | **Settings → Import/Export → Export content**. You get a `.json` file. |
| Webflow | **Export** in each CMS content type gives a `.csv`. For the pages, export the code as a `.zip`. |
| Hugo, Jekyll, Astro, Eleventy | Pack the folder with the Markdown files and pictures into a `.zip`. Alerts such as `> [!TIP]` become callouts, and the title of a picture becomes its caption. A post with a later `date` waits for that day. |
| Web pages | Pack the folder with the `.html` files, styles and pictures into a `.zip`. It does not matter if they all sit in one folder inside it. |
| A site that an AI made | Ask for finished HTML pages and pack them as above. See [Pages from an AI builder](#pages-from-an-ai-builder). |
| Another system | There is a guide: [Move from Drupal](@/run/drupal.md), [Move from Squarespace](@/run/squarespace.md), [Move from Wix](@/run/wix.md), [Move from Contentful](@/run/contentful.md), [Move from Sanity](@/run/sanity.md), [Move from Strapi](@/run/strapi.md), [Move from Payload](@/run/payload.md) and [Move from Directus](@/run/directus.md). |
| A spreadsheet or a script | `.csv` with the names of the columns in the first row, or `.json` with a list of objects. |
| Another Gesso | Not the ZIP from **Download the content**: it is made for other systems, and only its texts and pictures come along. To move a whole site, [restore a backup](@/run/backup.md). |
| A feed | Enter the address of the site or of its RSS or Atom feed under **From an address**. Feeds usually hold only the newest posts. |

Files can have up to 512 MB. **Leave the old site online until the import is done.** Most exports only name the pictures, and Gesso fetches them from there.

### Pictures in the same file

If the old site is gone, or slow, pack its pictures and the export of WordPress or Ghost into one `.zip`. The names of the folders have to be those of the old site, as far as you have them: `wp-content/uploads/2024/05/oven.jpg`, or only `2024/05/oven.jpg`. Pictures in one folder without the year and month work too, if no name is there twice. Gesso takes what it finds in the `.zip` and asks the old site for the rest.

## Look at the plan

- **What visitors see.** Publish what was public, or bring everything in as drafts. Drafts, private and password-protected posts are never published. The start page of the old site can become your home page. Items that were waiting for their day, or that have a day of publication still to come, go online on that day, if you like.
- **Menu.** A site without a menu gets a header with the menu of the old site, a footer, and colors that go with them. When the export has no menu, Gesso makes one that leads to the lists and pages. If your site has a menu, you choose whether the old one takes its place.
- **Colors, fonts and sizes.** When the export says what the old theme used, those become colors and sizes of this site with the names they had, so that the pages look much like before. A site without a menu gets them unless you say no; on any other site you have to ask for it, because its colors and fonts change too. Fonts are not copied: the one most like it stands in, and you can choose another under **Design**. Without the look, the imported pages keep their colors as plain values.
- **Forms** of Contact Form 7, WPForms and Gravity Forms, and those that Elementor, Divi and Bricks draw on a page, become forms of this site at the same place. What people sent through the old ones stays there. Questions that a form here does not know, such as a file or a payment, are left out and listed. Because a form takes messages the moment it exists, this needs the right to publish.
- **Here already.** Items of an earlier import are found again, also when you have edited or renamed them since, and left out. So a newer export of the same site brings only what is new. You can import them once more as copies.
- **What stays at the old site** names comments, messages people sent through forms, and what plugins showed, before you start.
- **Content types.** WordPress posts become a content type called **Posts**, with categories, tags and authors as content types of their own that the posts point at. Each can go into a new content type, into one you have, or be left out. Open **Fields** to see an example of each value and choose where it goes. Fields of another type are not offered. A new content type takes the name you give it, and the name of one item.
- **Spreadsheets.** Gesso suggests the type of each column: text, a number, a date, yes or no, a link and so on. Choose another one next to the column, for example **Number** for prices such as `49,50`. Values that do not fit are counted there and left out. A column with a date can be the **Day of publication**. A file rarely says whether its rows were public, so they come in as drafts, unless you tick that they were. A row without a title gets a name such as “Item line 4” and stays a draft either way. The plan and the report name each of them under **Without a title**.
- **Layouts.** For new content types, Gesso makes a layout for the items, and a page that lists the posts, so that the blog is there at once. Design them afterwards like any page.
- **Pages** become pages.
- **Addresses in use.** An address your site uses already is not taken away. Import those items under a free address, or leave them out. Only a draft of yours that was never public makes room.
- **Pictures and files** go into the media library with their descriptions. Only the hosts you tick are asked. Videos and audio files that the old site played itself play in the text again, and files it offered for download stay links to the file. A video that no browser plays becomes a link too.
- **Writers** keep the names that the export gives them. Webflow names them by the last part of their address, such as `mara-lind`. Choose the account of somebody who works here, and the items belong to them.
- **Old addresses** such as `/2024/03/my-post/` lead to the new page. Some cannot, such as `/?p=12`: the plan lists them, so that a server in front of the site can redirect them. A Webflow export holds no old addresses. A spreadsheet or JSON file holds them if it has a column `permalink`, `path` or `aliases`. Without them nothing is redirected. If the old site had its posts at `/blog/`, change the address of the new content type to `blog` after the import, and links such as `/blog/my-post/` work again.
- **What does not come along** lists shortcodes, blocks, settings of plugins and themes and comments, with the posts they are in. Other menus of the old site are listed with their new addresses, in case you want to build them under **Design → Menu and footer**.

Dates stay as they were. Links between the pages of the old site lead to their new addresses, also those of WordPress that name a page or a picture by its number, such as `/?page_id=17`.

A post without a summary gets the beginning of its first paragraph as one, for lists. Its own page does not show it.

## While it runs

You can close the page, and stop the server: the import goes on where it was. If the server breaks off by itself, the import is tried once more and then waits for you. **Stop** keeps what is done, with everything that is online by then on the site, and **Go on** continues. If the old site does not answer, the import waits. Go on when it is back, or go on without the missing files: then nobody waits for that server again, and the report names what is missing. If somebody chose another menu or start page in the meantime, that one stays, and the report says so.

When it is done, the report has links to everything that was made, what could not be imported, and why.

## Hold old and new beside each other

The report lists every page that came in, those with something missing first: lines of the old page that are not on the new one, and links that lead nowhere. **Compare** asks the old site for that page and shows what it says line by line, with the missing lines marked, beside your draft. It also adds up what a browser has to load for each: the page, its styles, its scripts and its pictures. Gesso only asks when you select the button, reads the page once and keeps nothing of it. When the old site does not answer, you see the lines that the export knows about.

Next to it stands how long people have worked on this move: the time between your choices and between changes in the editor. A break of more than five minutes does not count, and neither does what a program changed.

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

Taking back needs the right to delete. When visitors see something of the import, it also needs the right to publish, and the approval if your site [asks for one](@/run/approval.md#what-needs-an-approval). **Go on** after a stop asks for the same again.

## If it went wrong

- **The file cannot be read.** The message says why. A folder has to be packed as `.zip`, and a spreadsheet saved as `.csv`.
- **Empty pages.** Some sites are empty until a program writes them in the browser. Save the page with your browser and import that file.
- **The import waits.** The old site does not answer. Choose **Go on** when it is back, or go on without the missing files.

## Pages from an AI builder

Export the site as HTML, with its styles and pictures, and pack the folder into a `.zip`. A single `.html` file from a chat is enough too, in a `.zip` of its own.

Gesso works out what each block looks like on a computer, a tablet and a phone, from the styles in the archive, and turns the page into blocks that you can edit. That includes variables, nested and layered rules, and pages that load Tailwind CSS with a script: the names of the classes are read, the script is not run. Questions that open, tables, lists, known icons, buttons and pictures behind a section get blocks of their own.

What needs another look afterwards:

- **Empty pages.** Some builders export a page that is empty until a program writes it in the browser. The import refuses it and says so. Ask the builder for finished HTML pages, or open the site, save the page with your browser and import that file.
- **Forms.** A form becomes a form block that is empty. Choose one of your forms for it; until then visitors do not see it.
- **The menu on phones.** If a script opened it, the button is left out and the links stay hidden on phones. The header of your site has a [menu](@/write/change-a-text.md) of its own.
- **Movement.** Animations, sliders and effects while scrolling are gone. What they would have shown at the end is there.
- **Drawings and fonts.** A drawing in the code that is none of the icons in Gesso is left out, and so are fonts from other servers. Letters filled with a gradient get one color.
- **Exact places.** Something that is moved with `transform` stands where it would without it.

The report of the import lists what was left out on each page.

## From the command line

On the server, `gesso import` does the same without a browser. Stop Gesso first. The command shows how many entries, pages and pictures come in and how many of them go online, and asks before it begins:

<!-- not run: it needs the export of a site -->
```sh
gesso import --data-dir ./data export.xml
```

`--drafts` brings everything in as drafts, `--yes` begins without the question, for scripts, and `--site-url` names the old site when the file does not. It imports in the name of the owner. If there are several, choose one with `--user`. With Docker Compose:

<!-- not run: it needs the export of a site -->
```sh
docker compose -f deploy/docker-compose.yml stop gesso
docker compose -f deploy/docker-compose.yml run --rm -v "$PWD/export.xml:/export.xml:ro" gesso import /export.xml
docker compose -f deploy/docker-compose.yml start gesso
```

Everything else is a choice of the editor: which content types and fields, the menu, the look, the writers and the differences between locations. The command takes what the editor suggests. The report is in the editor too, and there you take the import back or go on with one that stopped.

## Many locations

One export with a page or an entry for each location, or one website for each: both become a content type called **Locations**, with one design for the page of every location.

For a network of websites, or separate websites of one brand, Gesso compares the pages. What all of them say is stored once. The address, the phone number, the hours, the people and the name of the town belong to each location. Everything else that is different at one of them is shown to you before the import:

- a service that the others offer and this one does not
- a price of its own
- a sentence in other words
- a section or a page that only this location has

Choose for each whether it stays so, or whether the location follows the others. You can answer a whole group at once.

The import turns on the add-on **Locations** and sets it up with what it found. Afterwards you do not work through a hundred pages, but in one screen:

- **Who offers what** has the services, with the exceptions and prices that you kept.
- A sentence in other words is the **own version** of that location, in a part of the layout that is **Free to change**. **Use the shared one again** ends it.
- A section that only one location has is under **Added by locations**, when it is made of headings, texts, pictures and buttons. Anything else stays in the field **Only at this location**.
- **Change for many** changes a price, an opening time or a section for all of them, as [Many locations in one website](@/run/locations.md) says.

A picture or a link that differs is a field of each location. If your site has locations already, the new ones join them and take your layout. If those are in another content type, the import says which one to choose. Taking the import back takes this back too.

Old addresses such as `/denver/contact/` lead to the page of that location. If the websites had web addresses of their own, those can only lead here once they point at this site.

## Good to know

- Up to ten imports of a site can wait at a time. **Delete** in the list of your imports makes room. Files that could not be read do not count.
- A file you uploaded but did not start is removed after 30 days. After an import only its report stays, unless files are missing or drafts wait: then the export is kept for 30 days.
- An upload that waits is not part of a [backup](@/run/backup.md#what-a-backup-holds). What was imported is.
- Gesso fetches files only from public addresses, never from your own network. It never asks for the password of the old site and changes nothing there.
- A WordPress site at its address is asked one question after the other, with a pause in between, and at most 1,500 of them.
