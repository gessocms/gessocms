+++
title = "Editor"
description = "The canvas, Design and Content tabs, new pages, publish, versions, and media."
+++

Open `/editor/` after you [sign in](@/first-site.md). The workspace is the dashboard plus the visual editor. This page is the editor itself: canvas, layers, Design, Content, versions, calendar, review, comments, and media. Dashboard, starters, collections, appearance, forms, and analytics are in [First site](@/first-site.md). Auth, roles, and devices are in [Auth & team](@/auth.md).

Open a page to start in **Edit**. Click a heading, paragraph, link or button on the page and type. Your words are saved when you pause. Press Enter to finish, or Escape to go back to the text you started with. On a phone, choose **Page content** to use the same fields in a list.

## Add or change content

Select an item in **Page content** to change its wording, link destination or image description. Changes are saved as you type. Use **Move up** or **Move down** to change the order within its section.

Choose **+ Add** to insert a block after the selected item. For an image, upload a file or select a thumbnail from your library. Choose **Choose image** on an existing image to replace it.

On desktop, choose **Focus** to hide the side panels. Choose **Exit focus** or press Escape to bring them back. When typing on the canvas, Escape cancels the edit first.

Switch to **Build** for the full layer tree, design controls, collections and AI tools. Select **Edit** to return to writing.

## Saving

There is no save button. The top bar shows where your edits are:

- **Saving…** and **Saved**: on their way to the server, or stored there.
- **Offline, will retry** or **Not saved, will retry**: the server cannot be reached or is busy. Keep working. Your edits are stored in this browser from the first letter you type and are sent again until they arrive, even after you close the tab or the browser stops. Select the status to try at once.
- **Needs attention**: Gesso needs a decision from you. A panel says why and offers the choices that apply, such as **Retry**, **Discard this edit** or **Sign in**. **Copy mine** puts your unsaved wording on the clipboard. Nothing is dropped until you choose.

Edits wait in the browser where you made them. Clearing that browser's site data removes the ones that are not saved yet. Closing the tab while edits are waiting asks you first. If someone else signs in in the same browser, your waiting edits stay there until you sign in again. They are never saved under another name.

A drag on a number, a colour pick or a stretch of typing counts as one step for **Undo**.

## Working with other people

The initials next to the status show who else has the page open. Their changes appear on your canvas within a few seconds, as long as none of your own edits are waiting. Two people can edit one page at the same time: edits to different blocks, or to different settings of one block, are combined.

When you both change the same thing, nothing is overwritten. The panel shows your version beside theirs. Choose **Keep mine** or **Use theirs**. Your answer covers what the panel shows. If they also changed something else that you edited, Gesso asks about that next. If the block was deleted meanwhile, copy your text and place it somewhere else.

Publishing uses the draft you are looking at. If someone changed it a moment before, Gesso says who, loads the latest version and lets you check it before you publish again.

## Layers

In **Build**, the Layers panel is the page tree: sections, containers, and blocks. Select a row to highlight it on the canvas and load it in Design. The canvas and the panel both scroll to what you select or add, and closed branches open for it. **Add** and **Remove** stay at the top. Reorder with **Move up** / **Move down**. Nested structure matches the published HTML. Removing a block does not delete comments that were attached to it; those threads stay under **All on page**.

## New page

**Menu → New page** asks for a title and a path. The path is made from the title: `Über uns` becomes `/uber-uns/`. It may have up to six levels, as in `docs/setup`. Each is lowercase letters, numbers and hyphens, at most 64 characters. Leave it empty for the home page. When an address is taken, Gesso says by what. Viewers cannot create pages.

The first page on an empty database also creates a site named Site with domain `localhost`. After that, new pages join the site you already have.

### Name and address

**Rename or change address** is in the page's **Menu** and under **More** on its card in **Pages**. The address follows the same rules as for a new page. On a live page the new name and address reach visitors when you publish, and the old address then leads to the new one.

**Make home page**, in the same two places, puts a published page at `/`. The page that was there gets the address back that it had before, or a free one if it never had another.

## Publish

Choose **SEO** in the top bar or **Menu → Page SEO** on a narrow screen. Review the search and social previews, set the canonical URL and indexing preference, and manage redirects. Choose **Save SEO draft** before leaving. On a published page, a metadata change makes **Publish changes** available even if you leave the page content untouched.

**Publish** and **Publish changes** open the pre-publish checklist. Gesso waits for pending edits and checks the title, description, indexing preference, main heading, images and empty or placeholder link destinations. For links such as `/` and `/about`, Gesso checks the page being published, live pages and redirects. It flags missing pages and draft-only destinations separately. It skips external URLs and nested paths. Use **Edit SEO** to fix metadata, save the draft and choose **Back to checklist**. Use **Cancel** to return to the canvas.

The checklist also lists what the draft changes on the live page: each block that was added, removed, moved or edited, with its text, link, image and styles before and after, and the page settings such as the title, address and description. **Show both pages** puts the live page beside the draft. Everyone who opens the checklist or a review sees this list.

### Comments and inbox

Open **Comments** in the editor toolbar, or in the **Menu** on a phone, to start a page discussion. To discuss a particular block, select it on the canvas or in the layer tree, then choose **Comment on block**. Use the block link in the thread to find it again. A removed block leaves its conversation available under **All on page**. Everyone except viewers can reply, resolve and reopen discussions. Write `@` and a name to mention someone. Viewers can read them. Comments stay in the editor and do not change the draft or its approval status.

On the dashboard, **Inbox** brings open discussions, review requests and requested changes together for everyone who can comment. Filter by **Comments** or **Approvals**, then follow a page title to the conversation or checklist. A review shows who sent it, or who asked for changes, and when. Resolving a discussion takes it out of the inbox. Reopening it brings it back.

The dashboard bell shows your latest 100 notifications. People who can comment receive notices for comment activity, and people who can approve receive new review submissions. Review decisions go to the submitter. Your own actions do not notify you. Mark individual notifications or all of them as read without affecting anyone else’s inbox. The bell refreshes when you open it, return to the tab or spend a minute on the dashboard.

### Editorial review

Open **Request editorial review** in the checklist, add context and select **Submit for review**. This enrolls the page in review and stops any pending release. Someone else with the approve permission can **Approve draft** or **Request changes** with a note. A person who edited the draft since it was last approved cannot approve it. Approval lets an editor publish or schedule the reviewed draft. Changes to an approved or submitted draft require another submission. Only an owner can choose **Remove requirement** to return to direct publishing. If you work alone, leave review off. To require approval for the whole site, see [Roles & review](@/governance.md#require-approval-before-publishing).

### Publishing calendar

Open **Calendar** in the dashboard to see scheduled releases in your local time zone. Select a day to see its pages. The **Awaiting review** queue covers the site across all dates. Select a title there to open the review checklist. You can close the checklist to inspect the page and reopen it with **Publish** or **Publish changes**.

For a future release, open **Schedule publishing** in the checklist, choose a date and time in the displayed time zone, and select **Schedule**. You can close the checklist. Reopen it and choose **Manage schedule** to change the time or cancel. Publishing immediately clears the schedule.

The server stores the schedule and checks for due pages while running. If it was offline, eligible overdue pages publish after restart. Changes to the draft, including SEO edits and image replacements, stop the schedule. The person who scheduled the page is told why. Review the new draft and schedule it again. The person who scheduled the release must still have publishing permission. Scheduled releases update the live snapshot and rebuild the static site Gesso serves at `/`.

**Publish now** updates the live snapshot and the static HTML at `/`, then tells you whether visitors see it and where. See [Publish](@/publish.md#is-it-live). The checklist also names collection lists that have nothing to show and sample addresses left from a starter. When there are recommendations, **Publish anyway** lets you proceed. For example, an intentionally excluded page can still be published. Failed saves block publication. **Menu → View live page** opens the page as visitors see it. **Menu → Unpublish** removes the published snapshot while keeping the draft. For the home page it first offers another page for the front of the site. Only editors and owners can publish; contributors see **Submit for review** instead. Set the public address and language, download a zip or configure deploys under **Settings**.

## Versions

In **Menu → Versions**, select **Compare** beside a saved version. The two read-only previews show the saved page and current draft, with counts for added, removed, edited and moved elements. This comparison covers the page canvas. It does not compare SEO or recover earlier copies of shared assets. Select **Compare** again to close it. Each version shows its name, when it was saved, and by whom.

**Menu → Versions** saves a named snapshot of the open page, restores one, or deletes it. Restore and save also wait for pending edits, and they refuse to run while edits cannot be saved. If someone else changed the page since you loaded it, Restore shows their version first. The change log behind undo and redo is stored per page; the top-bar undo and redo buttons are the way you step through it.

## Design

In **Build**, choose **Design** to adjust spacing, typography, color and layout. Changes apply to the canvas as you type. Undo and redo are in the top bar.

The canvas uses the stylesheet of the published site, so what you see is what visitors get. The theme, web font, header, menu and footer around your page are shown too. They are locked here: point at one and choose **Edit in Components** or **Edit in Navigation** to change it. An embed is shown as a card of the right size, because the canvas does not load other sites. The canvas menu also shows links to drafts, which visitors do not see.

Color fields take a hex value, a CSS color or a color of the theme, such as **Theme accent**. New buttons use the theme.

### Formatted text

A paragraph is plain until you format it. Double-click it on the canvas and use Ctrl/Cmd+B, I or K for bold, italic or a link, or choose **Add formatting** in the panel to open the [writing editor](#writing), with headings, lists, tables, pictures and embeds. Text that has any of those is edited in the panel; a text of one paragraph can be edited on the canvas too. One block holds up to 32 KB of text with its formatting. For longer articles use a collection with a `richtext` field.

### Tablet and phone styles

The device buttons choose which screens a style change applies to. They are in the top bar, or in the **Menu** on a narrow screen:

| Device | Applies to |
| --- | --- |
| Desktop | every screen size |
| Tablet | 768 px and narrower |
| Mobile | 480 px and narrower |

Tablet and phone start from the wider sizes. Change a field in **Mobile** and only phones change. A field set for the current device has a **Reset** button that goes back to the wider value, and **Reset all** clears every one on the block. On a wider device, the panel notes which fields are set separately for a smaller one. Only styles can differ per device; text and images are the same everywhere.

For columns that should stack on a phone, set **Direction** to column in **Mobile**, or turn on **Wrap** for all sizes.

## Content

The Content tab is pages and collections as rows, not the visual tree. You can add a collection, add fields, and add and edit items. Viewers can read this tab; only owners and editors change collections and fields.

### Edit an item

An item has a draft and a live version, like a page. **Save** keeps the draft, and visitors see it when the status is **Published**. A draft may be unfinished: required fields and limits count when you publish, and Gesso then marks everything that is missing at once.

Two people can edit different fields of the same item. If somebody else changed the same field since you opened it, Gesso shows both versions and asks which one to keep. An item that a colleague took offline stays offline when you save.

Deleting an item moves it to the trash and takes it off the site. If other items point at it, Gesso names them first.

### Show a collection on a page

1. In **Build**, choose **Add → Collection list**.
2. In **Design**, pick the **Collection**. The list fills with its published items, newest first unless the collection has another order, exactly as visitors will see them.
3. Set **Show** to a number to show only the first few items. Leave it empty for all of them, up to 1,000.
4. Select a block inside the list to choose what it shows: **Text from**, **Image from** or **Link from** a field.

You design the first item; the others repeat it. To add another field, select a block in the item and add a heading, paragraph, image, link or button beside it. Draft items are not shown. Once the page is published, publishing or changing an item updates the list on the live site.

A new collection starts with one required Title field (`title`, text). **New field** adds another. You can edit a field's name, key, type, required flag, and position, or remove it. Keys are `[a-z][a-z0-9_]*`, at most 64 bytes. The types are listed under [API](@/api.md#field-types).

A collection that something still lists cannot be deleted. The message names the pages, the header, the footer or the saved component.

Removing a field deletes its values from every item in the collection. Changing the key of a field keeps the values, and the blocks that show the field follow. Changing the type converts the values where that is safe, for example from text to long text. When some values would be lost, Gesso says how many and changes nothing. Making a field required counts the next time an item is published.

### Writing

A `richtext` field opens in a writing editor. What you see is what is saved: clean HTML, with the look of your published pages.

- **Type `/`** at the start of a word to add a heading, list, task list, quote, code block, table, image, embed or divider. Keep typing to search, use the arrow keys, press Enter.
- **Markdown works as you type:** `## ` for a heading, `- `, `1. ` or `[] ` for lists, `> ` for a quote, three backticks and a language for code, `**bold**`, `*italic*`, `~~struck~~`, `==highlighted==`, `` `code` `` and `[text](address)`. Backspace right after takes the change back.
- **Paste** from Word, Google Docs, Notion, a spreadsheet, a web page or a Markdown file. Headings, lists, tables, links and code keep their structure; fonts, colors and hidden markup are left out. Ctrl/Cmd+Shift+V pastes plain text. Paste an address over selected words to link them, or a video address in an empty line to embed it.
- **Pictures** can be pasted, dropped, uploaded or chosen from the library. They are stored in your media library, and **Save** waits until they are there. Select a picture to set its size, alt text, caption or link. A red dot on **Alt text** means it is still missing. A picture that a pasted page loads from another address is not copied: the text keeps a card where you can choose one from your library.
- **Links** go to an address or to a page of the site (**Choose a page**). Ctrl/Cmd+K opens the form.
- **Tables** show their tools when the cursor is in one: rows, columns, a heading row, merge and split. Tab goes to the next cell, and adds a row at the end.
- **Embeds** play on the published page. The editor shows a card, because it loads nothing from other sites.

The line below the text counts words and estimates reading time at 228 words a minute. **Write in full screen** (Ctrl/Cmd+Shift+F) leaves only the text, in light or dark. Escape or **Done** goes back, with the same undo history. Ctrl/Cmd+F finds in the text.

| Keys | |
| --- | --- |
| Ctrl/Cmd+B, I, U | Bold, italic, underline |
| Ctrl/Cmd+Alt+2, 3, 4, 0 | Heading, subheading, small heading, text |
| Ctrl/Cmd+Shift+7, 8, 9 | Numbered, bulleted, task list |
| Tab, Shift+Tab | Nest a list item, or bring it back |
| Alt+Up, Alt+Down | Move the line or list item |
| Alt+F10 | Go to the tools. Arrow keys move along them, Escape returns to the text. |
| Escape, then Tab | Leave the text |

Undo in the text is separate from undo on the page. An item is saved with **Save**, not while you type.

## Media

**Menu → Media** opens the library. It takes:

| Kind | Formats | Largest file |
| --- | --- | --- |
| Images | JPEG, PNG, GIF, WebP, SVG | 25 MB |
| Documents | PDF, text, CSV, Word, Excel, PowerPoint, OpenDocument text and sheets, WebVTT captions | 50 MB |
| Audio | MP3, M4A, Ogg, WAV | 200 MB |
| Video | MP4, WebM | 200 MB |

Choose one or more files, or drop them on the library, and select **Upload**. They are sent one after the other; each shows how far it is and can be stopped. The server goes by what is in a file, not by its name or type, and refuses web pages, scripts, documents with macros and anything it does not know. Images are encoded again so that hidden data such as the place of a photo is gone, and get smaller sizes for small screens. Other files are kept as they are, so remove private details from them first.

Filter the library by kind and format, and search it by name or alt text. Select a file to see its preview, size, length, and a download. Audio and video play there, and a PDF shows its pages. Change the name there too: it is what a visitor gets when saving a document. **Copy the address** is for places that ask for a link. **Used in** lists every place that shows the original or a generated size: pages with their SEO images, collection items, the site header, footer, icon and saved components, forms, plugins, and changes that wait for review. For a page it says whether that is the draft, the published version, or both. Saved versions are counted below the list. External sites that link to the file are not known to Gesso. When choosing an image for a block, selecting a thumbnail inserts it directly.

To link to a file, select a button or link on the page and choose **File** under its address, or choose **Choose a file from the library** where formatted text asks for a link. The file becomes part of the published site.

To add captions to a video, select it and choose **Upload captions** with a WebVTT file (`.vtt`) for each language. The language is taken from a name such as `tour.en.vtt`. The player in the library shows them.

Select a file and choose **Replace in drafts**. Select another file of the same kind and confirm to update every saved draft that uses it: image blocks, links, formatted text, collection fields and social preview images. Gesso keeps the original file, per-block alt text and published snapshots. It uses the same responsive width when available and otherwise uses the new original. Review the affected pages and items and schedule or publish them again.

Deleting a file that is used somewhere asks first and names the places. If it was on the live site, the site is updated at once, so that no copy stays public.

**Unused only** finds files that none of these places use, saved page versions included. External sites can still depend on them. The filter never removes anything.

To describe an image or correct its description, select it, change **Alt text** and choose **Save name and alt text**. Leave it empty for a decoration. Pages that gave the image a text of their own keep it. Where the text comes from the library, for example in a collection list, the live site is updated.

For new PNG uploads and imports, Gesso tries a second lossless compression pass on each full-size image and responsive size up to 4 megapixels with a baseline encoding up to 4 MiB. It keeps the smaller encoding. This does not rewrite existing assets.

Files live under `{data_dir}/media/`. Public URLs look like `/media/<hash>.png`. The picker is loaded the first time you click Media, so it is not in the initial editor script.

The limits are settings of the server, see [Deploy](@/deploy.md#environment-variables). Viewers can list media; they cannot upload or delete.
