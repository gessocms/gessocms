+++
title = "One brand, many websites"
description = "A head office shares pages with the website of each location. What is shared, how a change reaches everybody, and what a location writes itself."
weight = 54
[extra]
picture = "The screen of a head office with its locations and the button Send a change"
caption = "Each location is a Gesso of its own."
group = "Many locations"
+++

1. **Turn it on at the head office**
   **Settings**, **Add-ons**, **Tools**, **Brand network**. Then open **Locations** and choose **Head office**.
2. **Choose what to share**
3. **Invite each location**
   The invitation is shown once. The location pastes it on its own screen.
4. **Choose Send a change**

<!-- picture -->

## If it went wrong

- **A location is missing?** **Changed for many** says who and why. One that is switched off gets the change when it is back.
- **The change was wrong?** **Take it back** returns everybody to what was there before.
- **An invitation does not work?** It counts once and for seven days. Make a new one.

## Which one do I need?

A brand with many shops can have a website for each of them. Head office writes what is the same everywhere. Each location has a Gesso of its own, on the same server or on one of its own, and keeps what it writes itself. No other service is between them.

This page is about a website for each location. When each location is a page in one website, [Many locations in one website](@/run/locations.md) is what you want. Both can be on: the screen **Locations** is the same one, and shows first the locations with a page and below them those with a website of their own.

It is off until an owner turns it on: **Settings → Add-ons → Tools → Brand network**, on both sides. While it is off, nothing of it shows and nothing runs.

## Head office

### Start

1. Turn on **Brand network**, then open **Locations** in the menu.
2. Choose **Head office**, write the name of the brand, and **Make this head office**.
3. Under **Shared**, choose **Share something**: pages, shared parts, content types with their entries, forms and the look with the menu. What they need goes along by itself, such as pictures or a form on a page.
4. On the first screen, add your locations, one by one with **New location** or from a spreadsheet with **Bring a CSV file**. Each gets an invitation, shown once.
5. Choose **Send a change** and publish it.

The website of head office is a website like any other. Visitors see it if you publish it, or it is only the place where you write. What you share goes out as its drafts are, so you do not have to publish anything here first.

### What a location may do with it

| Setting | At the location |
| --- | --- |
| **Fixed** | Cannot be changed. This is where everything starts. |
| **Free to change** | Can be changed. From then on the location has its own version, and later changes do not touch it unless you say so. |
| **Filled in by each location** | A shared part that is a place: it stands on your page, and each location puts its own sections there. |

**What is free** says more. For a content type: which fields a location fills in differently, such as the price, and whether it can add entries of its own. For the look: colors and fonts, icon, menu, or header and footer. For a place: which blocks may stand there, and whether head office reads it before it goes online.

In an [order by hand](@/write/long-list.md), entries of a location stand among those of head office. A location gets your entries in your order, but where its own ones stand between them can change when you move one. An entry that you put last can come after those of the location. If a location moves one of your entries itself, that entry can stay where the location put it, also after you move others.

When you allow less than before, and a location wrote something of its own there, Gesso names the locations and asks: **Keep what is there** until you replace it with a change, or **Use the one of head office now**. When you stop sharing a page that a location changed, its version stays there and belongs to it.

Head tags and statistics are never shared, because they can hold scripts. Each website has its own.

### Values of each location

Write `{city}` or `{phone}` in a text, and each location shows its own: "Visit us in {city}, call {phone}". **Settings** on the same screen names the values, the table of locations fills them in, and a location can correct its own. A spreadsheet can also have the columns `groups` and `zone`, the time zone of each location. Before it is saved you see how every column is read. They work in texts, links, titles and descriptions. When the text of a link says `{phone}`, write `tel:{phone}` as its address too.

When this website also has locations with a page of their own, `{town}` and the other names of their fields stand for those in the layout of these pages. A name can mean only one of the two.

A text with a value belongs to locations. Head office cannot publish it on its own website, where nobody knows which city is meant.

If a value is missing, **Send a change** names it with its locations before anything goes out. What needs it does not change there until somebody fills it in. Visitors never see `{phone}`.

### Languages

A translation goes wherever its original goes, by the same rules, and it is never shared on its own. The website of a location gets the languages of head office that it does not have yet. A service that is off somewhere is off there in every language.

### Send a change

Edit what you like, on as many pages as you like. Then **Send a change** is one step for one location or for hundreds:

- **What**: everything that changed since the last time is chosen already.
- **Where**: all locations, all except some, or only some, by name or by group.
- **Name and time**: when it starts and ends, by the clock of each location. After the end, what was there before is back.
- **Before it goes out** says what it means: missing values, locations with their own version, sections of a location that would lose their place, and who cannot be reached. It names colleagues whose unpublished changes would go along, what still needs an approval, texts that are still those of the example, phone links that call one number everywhere, and when a planned change begins on each clock. **See it as it is in** shows a page with the values of three real locations.

When a location has its own version, you choose: **They keep theirs**, which is the default, or **Replace theirs**. A version that is replaced stays in the history of that page.

To be careful, send it to one or two locations first and look at them. Then open **Changed for many** and choose **On all the others too**.

**Changed for many** shows how far each one has come, who is missing and why. A location that is switched off gets it when it is back. **Take it back** returns everybody to what was there before. What was not there before the change disappears, and you read what that is before you do it. **Put it online again** sends the same change once more. **Home** and the **Calendar** show what is planned.

A new location gets what applies to it as soon as it connects. You do not send anything again.

### Services with exceptions

Share a content type, such as Services or Offers. Each of its entries is then at all locations, at all except some, or only at some. **Who offers what** shows entries and locations as one table: tick or clear boxes, a whole column if you like, and **Save and publish**. Choose the rule below the name of an entry to say it for all: **All locations**, **All except …** or **Only …**. "All locations except Austin" stays true for locations that join next year.

Where an entry is off, it is gone from lists, search, the sitemap and structured data. Its own page leads to the page above it, and links to it in texts of head office become plain text.

### Requests

A location asks, you approve or decline, singly or many at once. Requests to switch a service on or off are above the table of **Who offers what**. What a location wrote in a place that you read first is under **Added by locations**. The menu shows how many wait. Nothing changes until you approve. For a location that you trust, tick **It switches services on and off without asking**.

**Added by locations** lists the sections that locations wrote. **Use for all locations** makes a shared part of one, as a draft. Its pictures do not come along; the screen says so.

## A location

### Connect

You need the invitation from head office. It counts once and for seven days.

- **You have a Gesso already:** turn on **Brand network**, open **Locations** in the menu, choose **A location** and paste it. Your pages stay as they are.
- **You have a new, empty server:** run this once, then start Gesso as usual and make an account on its first screen.

<!-- not run: needs the invitation of a second site; the tests in crates/gesso-server/src/brand use one -->
```sh
gesso join gesso-location-eyJhIjoi…
```

The screen is called **Head office** now, in the menu too.

### What is new

Head office decides whether its changes go online by themselves or wait for you. When they wait, the screen lists what is new, changed or gone, and **Take it over** puts it online. **Back to the version before** undoes the last one, until there is something newer.

When an address of head office is taken by a page of yours, yours stays, and the screen says so. **Move the page in the way to the trash** makes room. For anything else that stands in the way, **Use the one of head office** ends it.

### Your own

- **Your own sections**: places that head office keeps on its pages. What you put there stays when the pages change. If a page loses such a place, your sections are kept, but no page shows them.
- **What you offer**: switch a service on or off, or ask for it with a reason and a day.
- **Facts about your location**: address, phone and the like.
- **What you changed**: things with a version of your own. **Use the one of head office** ends that.
- Pages, posts and pictures that you make yourself are yours. Head office does not see or change them, except for the sections in its places.

### Leave

**Leave this brand** keeps every page online as it is. From then on you can change all of it, and nothing more comes from head office. When head office removes a location, the same happens at the next contact.

## How they talk to each other

- Head office tells its locations when something is new. They fetch it. A location also asks when somebody opens its editor and it has heard nothing for an hour, and when its server starts. Nobody asks every few minutes.
- A location that cannot be reached is tried again after seconds, then minutes, then every hour, and once a day after two weeks.
- Only pages that changed are fetched and published. Pictures are fetched once.
- Both addresses have to be reachable with https. For websites in one private network, or on your own computer, start all of them with [`--brand-local`](@/run/settings.md).
- Update head office last: a location with an older Gesso says that it needs an update, and stays as it is until then.

### What is checked

- The invitation holds the key of head office. A location takes over only what is signed with it, for this location, as an answer to its own question, and newer than what it has. Whoever takes over the address of head office without its key gets nowhere, and an old answer cannot be sent again.
- Whoever has the key as well can send pages, and nothing else: what arrives is checked like an edit, scripts are not part of it, and pictures are made anew. Nobody at head office can sign in at a location, read its messages or change its settings.
- Head office knows a location by a secret of its own, which it keeps only as a print. One location cannot speak for another.
- After [moving](@/run/move.md) or [restoring](@/run/backup.md#what-a-backup-holds) a location, make it a new invitation and connect again. A copy of a website must not speak for the first one. A head office that moves keeps its locations as long as its address stays the same.

### Many of them on one server

Each location is a program of its own with a folder of its own. At rest it does nothing. [Small servers](@/run/monitor.md#small-servers) says how to make one smaller.

Measured in one run on December 27, 2026 with Gesso 0.0.1 (commit `2bdc1f77`): one head office and 120 locations as 121 programs on one laptop (Apple M5, 10 cores, 24 GB, macOS), each website with ten pages and four services:

| What | Measured |
| --- | --- |
| Memory of all together, at rest | 2.8 GB, 23 MB for each |
| Processor of all together, at rest | one percent of one core |
| One change of one page, until visitors of all locations see it | 2 seconds, with 15 seconds of processor time in all |
| Taking that change back everywhere | 1 second |
| 120 new websites from their invitations, until they show the pages | 6 seconds |

On a server with fewer cores a change takes longer: count 0.13 seconds of one core for each location and page. `scripts/brand-network.py` in the source of Gesso repeats this on your computer.
