+++
title = "Put an old version back"
description = "Visitors see something wrong? One click brings back what they saw before."
weight = 5
[extra]
picture = "The history of a page: versions by day at the side, and the page with changed words marked"
caption = "New words are marked, and words that went are crossed out."
group = "Every day"
+++

**You have just published.** Choose **Put the old version back online** in the message at the corner. Visitors see what they saw before. Your draft stays as you wrote it.

**It was earlier.** Take the version you want out of the history:

1. **Open the page and choose Menu, then History**
   For a post, History is in the **⋯** menu.
2. **Choose a version**
   The page shows what was different then.

<!-- picture -->

3. **Choose Restore this version**
   It is your draft now. Visitors do not see it yet.
4. **Choose Publish**

**Nothing is published yet, and you want to start over.** Choose **Back to what is live** in the **Menu**. Your draft then says what visitors see.

## Bring back only a part

To bring back only a part, open **Put back some of it** below a version. It lists every block that is different now, with what became of it. Tick those you want and choose **Put 2 blocks back**. A block that was removed comes back where it stood, one that is new since then goes, and everything else stays as it is now, also what was written inside a block you put back. **Undo** takes it back in one step.

## If it went wrong

- **You restored the wrong version?** **Undo** brings back what you had.
- **The page is gone?** Look in the **Trash** at the top of **Pages**: see [Rename, move or delete a page](@/write/address.md#trash).
- **Another page has taken the old address?** Gesso says which one and changes nothing. Give that page another address first.

## What Gesso keeps

**Menu → History** shows the page as it was. The list has a heading for each day, and **Visitors see now** beside the version that is live. A line under each version says what was new in it, such as **“€4” is now “€48”**. Choose a version, with the mouse or the arrow keys, and the first change comes into view: new words are marked, words that went are crossed out, and dashed lines show what changed in another way. **What was new in it** compares a version with the one before, **What changed since** with your draft, and **Another version** with any other that you choose. **Show both side by side** has the two states next to each other, marks what differs in both, and scrolls them together. This covers the page canvas. It does not compare the search settings or recover earlier copies of shared assets.

Gesso keeps a version each time the page is published: the latest 20, then the last one of each day for 90 days, and of each month after that. While you edit, it also keeps how each hour left the page, called **While editing**: all of them for 7 days, then the last one of each day for 90 days, and never more than 8 MB for a page. It writes that with the next edit, so an idle server does nothing. There is a copy before a big change too: a restore, a change to many pages, a suggestion you keep, going back to what is live. Of those it keeps the latest 10. The live version and the one before it are never dropped. A version that somebody put back online says **Put back online**. Under **Keep the draft as it is now** you can keep up to 50 of your own under a name.

The version **Before a suggestion was kept** has a link to that suggestion. The one that visitors see has no button to restore it: **Back to what is live**, in the menu, does that.

**Restore this version** makes it the draft again. Visitors see it once you publish, and **Undo** brings back what you had, with the title and the search settings. What you or others wrote since then stays. Restoring waits for pending edits, and refuses to run while edits cannot be saved. If someone else changed the page since you loaded it, Gesso shows their version first. For single steps, use undo and redo in the top bar.

**⋯ → History** lists the versions that were kept: one for each time the item was published, by hand or on a schedule, one for how each hour of editing left it, and those you keep under a name yourself. Choose one to see what was new in it, what has changed since, or how it differs from another version, and **Restore this version** to bring it back as the draft. **Put back some of it** brings back single fields and leaves the others. The site does not change until you publish. Before a restore, the draft is kept as a version called *Before a restore*. Published versions and those from editing are kept as [for pages](#what-gesso-keeps). Of the others Gesso keeps the latest 10 copies from before a restore or a change to many items, and room for 50 with a name of yours.

## Who hears of it

Right after publishing a change, **Put the old version back online** makes visitors see what they saw before. Your draft stays as it is and says **Changes not published**. If another page has taken the old address in the meantime, Gesso says which one and changes nothing. If somebody published again after you, it says that too.

When you publish one page or item at once, the messages to webhooks and to a connected host wait for 30 seconds. The card says so: "Your host gets it in 30 seconds." Put the old version back within that time, and nobody outside hears of the new one. After that, messages may have left, and Gesso says so. What somebody has already read, or a feed reader has fetched, cannot be called back.

**Back to what is live** goes the other way: it makes the *draft* the same as what visitors see. It is in the menu of the page and beside the list of changes. **Undo** brings it back right after, and it is kept in the [history](#what-gesso-keeps).

Only pages that changed are rendered again, together with the pages that show a changed content type, or colors, fonts or a menu that changed. Everything else is kept as it is, and only files whose content differs are written.

What visitors look for comes first: new pages, the pages you edited, the front page, the beginning of lists, feeds and the sitemap. A page you take offline goes then too. You get your answer when that is done. After a change that every page shows, such as another menu, the other pages follow. If somebody publishes meanwhile, that goes first. Each page is replaced in one step, so visitors never see half of one, but for that time some pages can still have the look of before. If the server stops in the middle, it finishes the update at its next start.

Next to the public directory Gesso keeps `.public.gesso-cache`, a small database of what each page was made from and what it shows. With it, a new or corrected post, one that you take offline or give another address, or another description of a picture, is online without a look at all other pages. All pages are still looked at when the site has locations, when the search file of the Content API is on, when more than 160 pages can be different, as after an old post of a long blog goes offline, on a site with several languages also when more than 16 pages of authors, tags and other lists around an item can be different, and when the picture is the logo or the icon, is in the header, the footer or a template, or is in more than 64 items. It is safe to delete while the server is stopped. The next publish is then a full one.
