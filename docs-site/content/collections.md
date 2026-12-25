+++
title = "Content types"
description = "Posts, products, people: make a content type, choose its fields, write items, and look after a long list."
+++

A content type holds content that has the same shape and shows up in many places: posts, products, events, a team. Each one is an item. Design how items look on a page in the [editor](@/editor.md#show-a-content-type-on-a-page). This page is about the content itself.

Open **Design → Content types**. It lists every content type with the number of its items and how many are live. **New** beside a content type starts an item. A content type whose items have pages also has an entry of its own in the menu, and **More content** leads to the others. Press Ctrl/Cmd+K anywhere and type `new post` to do the same, or [search](@/editor.md#search) for an item or a page.

## Write the first post

A site without posts, such as one that began as a shop, has **Write news or posts** on **Home**. The search finds it too, for words such as `blog` or `news`. It makes the posts, their design and a page at `/blog/` that lists them, and opens an empty post. Visitors see none of it before you publish the first one. The card after that, or after you planned it, offers to put the list in the menu.

## Make a content type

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

**Also make the pages visitors see** is on for templates whose items have a page, such as Posts and Products. It makes a design for one item and a page that lists them all, for posts at `/blog/`. You do not have to open either: the list goes online together with the first item you publish. Without it, items use a built-in layout, and you can [design their page](@/editor.md#layouts) later.

The same templates are under **Settings → Add-ons → Content types**.

## Fields

Open **Fields** in the **⋯** menu of a content type. A field has a kind, a name, and rules such as the longest text or the lowest number.

| Kind | For |
| --- | --- |
| Short text, Long text | A line, or a few sentences |
| Article text | The [writing editor](@/editor.md#writing), with headings, pictures and tables |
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

Only people who may change the schema see these buttons. See [Roles & review](@/governance.md#roles-and-permissions).

## Settings of a content type

- **Names**, a description, and the field that names an item.
- **Pages.** Whether every item has a page of its own, and at which address: posts under `blog` are at `/blog/its-name/`. When you change the address of live items, the old one leads to the new one. The **layout** is the design of the page of one item. Without one, the pages use a built-in layout.
- **Usual order** for lists, feeds and programs.
- **Google and sharing.** The fields that give the name in search results, the description and the shared picture when an item does not set its own.
- **Feed and API.** Whether there is an RSS feed, which is there before the first item is unless the site [asks for approval](@/governance.md#require-approval-before-publishing), and whether published items can be read with the [public API](@/api.md).

## Write an item

The title and the text are in the middle. Everything else is at the side, or below on a phone.

**Nothing has to be saved by hand.** A new item is stored a moment after you type its first letter, and every pause saves again. The status at the top is the same as for a page: see [Saving](@/editor.md#saving). Without a connection your text stays in the browser and is sent later, even after you close the tab. Ctrl/Cmd+S sends it at once.

- **Address.** Made from the title until you set one or publish. Gesso says at once when it is taken, and by what. An item that was public once keeps its address when you change the title, also while it is off the site. If you change the address, the old one leads to the new one.
- **References.** Type to search. An author or a tag that does not exist yet can be made right there.
- **Pictures.** Choose from the library, upload, or drop files on the field. Drag a picture to another place in its gallery, or focus its handle and press the arrow keys. **Describe the picture** is for people who cannot see it.
- **Files.** A file field takes everything the library does: documents, audio, video and pictures.
- **Publication date.** The moment the item first goes live, unless you choose another, for an article that appeared elsewhere before. Lists, feeds, search engines and the public API use it. A date that is still to come turns **Publish** into **Schedule**: the item goes online then. The time is that of the [time zone of the site](@/publish.md#time-zone). An item that you take off the site and publish again keeps its first date.
- **Google and sharing.** Shows how the item looks in search results and when it is shared.
- **Comments.** For the item or for one field.
- **Preview.** The draft as visitors will see it, wide or as on a phone, in the layout of the content type or, without one, in the built-in one.

The arrows at the top go to the previous and the next item of the list you came from.

Two people can work on one item. Different fields are combined. When both changed the same field, Gesso shows both versions and asks which to keep.

### Publish

An item has a draft and a live version, like a page. **Publish** puts the draft on the site and into every list that shows it. What is missing is marked at its field.

When a visitor would notice something, such as a picture without a description or a broken link, Gesso says so first. **Go there** opens the field. Drafts that visitors would miss are ticked under **Also publish** and go online in the same step: what the item names, such as its author, its layout, the page that lists it, the home page, and what those pages link to. Other pages of the menu are offered without a tick. A draft that you leave out stays on the list without a tick from then on. An item that is live already is published at once when [nothing is new to look at](@/publish.md#check-before-you-publish).

After that, edits wait in the draft until you choose **Publish** again. **Put the old version back online** in the card that follows is [the way back](@/publish.md#put-the-old-version-back).

**⋯ → What changed** compares the draft with the site, field by field. **Back to what is live** drops the changes. There you can also ask for a review, or approve one, by the [same rules](@/editor.md#editorial-review) as for a page. Contributors see **Send for review** instead of **Publish**.

The sample items of a starter are drafts. They go online when you publish them, or tick them while you publish a page that lists them. A site whose first post is your own starts without them.

### Publish later

Open the arrow beside **Publish** and choose **On a day you choose…**. Pick a time, and the drafts that have to go out with the item. The item is then **Scheduled**: a line above its text says when it goes live, and **Change** moves or cancels the time. Drafts that were planned together move together, and are called off together if you want. The [rules for edits](@/editor.md#calendar) are those of a page.

### History

**⋯ → History** lists the versions that were kept: one for each time the item was published, by hand or on a schedule, one for how each hour of editing left it, and those you keep under a name yourself. Choose one to see what was new in it, what has changed since, or how it differs from another version, and **Restore this version** to bring it back as the draft. **Put back some of it** brings back single fields and leaves the others. The site does not change until you publish. Before a restore, the draft is kept as a version called *Before a restore*. Published versions and those from editing are kept as [for pages](@/editor.md#history). Of the others Gesso keeps the latest 10 copies from before a restore or a change to many items, and room for 50 with a name of yours.

### Trash

**Move to trash** takes an item off the site. When other items point to it, Gesso names them first and takes the reference out. **Undo** in the notice brings it back, and so does the **Trash** tab of the list. Once it is published again, its [old addresses](@/publish.md#redirect-old-links) work again too. Only an owner can delete an item for good.

## The list

A list stays quick with ten thousand items. Rows load as you scroll.

- **Tabs** show drafts, live items, live items with changes that wait, everything that is planned, and the trash. They [overlap](@/publish.md#where-it-stands).
- **Search** looks through all the text of an item.
- **Filter** combines up to five conditions, such as *Author is Ada* and *Published after 1 May*.
- **Tick** items to publish, unpublish or change them together. Drafts that they need are offered, as for a single one.
- **Columns** chooses what is beside the title and in which order. Choose a heading to sort by it.
- **Views** keep a search with its filters, order and columns under a name. A view is yours alone unless you share it with the team, which needs the right to change the schema. A content type has room for 50.

Search, filters and order are part of the address of the list, so you can send it to a colleague or keep a bookmark.

**Change many at once.** Tick rows, or the box at the top for all that match. Then publish, unpublish, change one field, or move them to the trash. Items that cannot be changed are named with the reason, and the others go ahead. Before a field is changed, each item keeps a version called *Before a bulk change*. For a field with several values, such as tags, choose whether to **Add** to what each item has, **Remove** from it, or **Replace** all of it.

**Order by hand.** Choose **Show the order by hand** in the **⋯** menu, then drag a row by the dots at its end. Lists on your pages can use this order.

**Export.** The **⋯** menu saves the list as a CSV file with every field. References are written by title, files by name.

| Keys in the list | |
| --- | --- |
| / | Search |
| Up, Down, Page Up, Page Down, Home, End | Move |
| Enter | Open the item |
| Space, Shift+Space | Choose a row, or all up to it |
| Ctrl/Cmd+A, Escape | Choose all, choose none |
| Alt+Up, Alt+Down | Move the row, in the order by hand |

## Delete a content type

**Delete** in the **⋯** menu of a content type deletes all its items for good. Gesso says how many there are, and how many of them are live, before it does. A content type that a page, the header, a shared part or another content type still uses cannot be deleted. The message names the places.
