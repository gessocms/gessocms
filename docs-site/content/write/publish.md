+++
title = "Publish, and see what is online"
description = "Your changes stay a draft until you publish. The label at the top says what visitors see."
weight = 16
[extra]
picture = "The publish panel with the address of the page, when it goes online, and the button Publish"
caption = "What is in the way, or good to know, stands above the button."
group = "Publishing"
+++

1. **Choose Publish**
   Is the page online already, and does your change raise no question? Then it is online at once.
2. **Read the panel, if one opens**
   It says what will happen and at which address, and names what needs your attention.

<!-- picture -->

3. **Choose Publish in the panel**
   A message in the corner says when visitors see it. **View** opens the page as they see it.

To take a page offline, choose **Menu**, then **Unpublish**. The draft stays.

## Publish several pages at once

In **Pages**, select **Choose several**, tick the pages, also across several screens of the list, and select **Publish**. Below each page stands what there is to look at. A page that cannot go online, or that needs a review, stays as it is, and Gesso says why. The others go online. Pages you ticked that have nothing new are named apart from the list. **More** has **Unpublish** and **Move to trash** for the same pages.

## What the label says

| | What visitors see | What waits |
| --- | --- | --- |
| **Draft** | nothing | |
| **Scheduled: May 7, 2027, 9:00 AM** | nothing yet | it goes online then |
| **Live** | what is in the draft | |
| **Live. Changes not published** | an earlier version | your changes |
| **Live. Changes go online May 7, 2027, 9:00 AM** | an earlier version | your changes, planned |
| **…, without later edits** | | the plan holds the text as it was when somebody scheduled it, and the draft has changed since |

Beside these, a label says **Offline from May 7, 2027, 9:00 AM** when it has an [end date](@/write/later.md#take-something-offline-on-a-day), or **In a release** when it goes online [with others](@/write/releases.md#what-can-be-in-a-release).

## What the message after publishing says

- **Published.** Visitors see the new version. The card has **View**, **Copy link** and, when there was an earlier version, **Put the old version back online**.
- **Updating the live site.** The server is still writing files. You can keep working or close the tab: the update belongs to the server, not to the browser.
- **The live site was not updated.** The card gives the reason, for example a full disk. Your changes are saved, visitors still see the previous version, and **Try again** repeats the update.

The same card appears when an update in the background takes long or fails, and shows the progress of a deploy. If a host such as Netlify does not have the latest version, the card says so. **Settings → Live site** shows the current state at any time.

## If it went wrong

- **Publish waits?** Something marked in the panel has to be solved first, or your last edit is not saved yet.
- **You see “Send for review” instead?** You may write, but somebody else publishes. See [Have a change approved](@/write/review.md).
- **It was a mistake?** See [Put an old version back](@/write/old-version.md).
- **The live site was not updated?** Your change is saved, and visitors see the version before. Choose **Try again**. If it fails again, show the reason to whoever runs the server.

## When Gesso asks, and when it does not

A change goes online at once when all of this is true:

- visitors see the page or the item already,
- nothing keeps it from being published, and your change brought no new problem,
- it brings no other drafts along,
- it needs no review,
- the draft holds only changes that you made or kept.

Problems that visitors saw before are not asked about again. The card says "1 older problem on this page" and leads to it.

Otherwise the publish panel opens. From top to bottom it has one sentence about what will happen, changes by others that go online with yours (**Also goes online: changes by Ana**), a plan that ends with it, the problems, each with the button that solves it, the drafts that can go out in the same step, **Show in the menu** for a page that the menu does not lead to (for the first post: **Show “Posts” in the menu**, ticked, because nobody finds the posts otherwise), and **When**: now or on a day you choose. The button says **Publish** or **Schedule**.

Exactly what the panel shows goes online. When somebody changes one of these drafts while you read, Gesso puts nothing online, names the draft and shows it again. That holds for every way to publish, also for [scripts](@/build/editor-api.md#what-you-were-shown).

A text keeps the names of those who wrote it until it is public, also when undo, an older version or a copy brings it back: a block pasted on another page, a shared part made of a section, a duplicated post.

Drafts that an agent such as Claude made, and that nobody has read, say so in the panel and in the lists. They are never ticked for you.

Visitors only see what is published. When a list on the page would be empty, a link would lead nowhere, or the site has no home page yet, the drafts that are missing are named under **Also publish**. Those with a tick go out in the same step, and nothing goes out that is not named there.

Gesso looks at the page as visitors would get it. It names pictures without a description, links to pages that do not exist or are drafts, connections that no longer work, and references to items that are not published. A dead link of the menu or of the layout is named as such, because it is the same on every page. Something that would stop publishing is marked, and **Publish** waits until it is fixed. **See the finished page** opens the draft in a new tab, exactly as it will be written. Scripts, forms and embedded videos do not run there.

**Also publish** lists drafts that visitors would miss, each with what its own check says. What another ticked draft settles is left out. A draft is on the list but not ticked when somebody has to look at it first: it holds changes by others, waits for a review, or still says something a starter made up. It counts what that is: a phone number, opening hours, prices, texts and pictures. On the page you have open, **Show what they are** leads to each. Change it, or tick the page when it is right as it is. A shared part of the page, or of a post layout, with changes that are not online is on the list too. When it does not go out, the card that says “Published” names it with a link. The screens under **Design** do the same for the parts around every page. Colors that make a text hard to read are only checked on the page you have open.

Before a page goes online, Gesso checks it, and [asks when something is new](#when-gesso-asks-and-when-it-does-not). It waits for pending saves, then checks the title, description, indexing preference, main heading, images, and empty or placeholder links. For paths such as `/`, `/about` and `/docs/setup` it compares the page being published, live pages, and redirects. Missing pages and draft-only destinations are flagged separately. External URLs and nested paths are skipped. Problems can be solved from the panel. Those that are only a warning, such as a page that is deliberately kept out of search results, do not hold up publishing.

## What changed

**What changed** in the panel lists what the draft changes on the live page: each block that was added, removed, moved or edited, with its text, link, picture and styles before and after, and the page settings such as the title, address and description. **Show both side by side** puts the live page beside the draft, and **Back to what is live** drops the changes. Everyone who opens the panel or a review sees this list.

## How the label is worked out

Gesso compares the draft with what visitors see. Undo your edits, and the page says **Live** again. A review is a second label beside these, never in their place: a page can be live and wait for a review of its changes.

The filters overlap for the same reason. A live page with a planned change is under **Live**, **Changes not published** and **Scheduled**. Under **Drafts** are only those that visitors cannot see and that nobody has planned. **Approved** has what somebody approved and nobody has published or planned yet.
