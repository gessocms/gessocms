+++
title = "Many locations in one website"
description = "A page for each shop, one change for all of them, services with exceptions, and what each shop may write itself."
weight = 53
[extra]
picture = "A change for many locations: what changes, at which ones, and the new page of three of them"
caption = "The button counts only locations where something changes."
group = "Many locations"
+++

1. **Turn on Locations**
   An owner opens **Settings**, then **Add-ons**, and installs it. On a new site, choose **More starting points** and **Several shops** instead: you get an example with twelve shops.
2. **Bring your shops**
   One by one, or as a table. See [below](#bring-your-locations).
3. **Change something for all of them**
   Open **Locations**, or **Shops** in the example, and choose **Change for many**. Say what changes and where, then publish.

<!-- picture -->

## If it went wrong

- **A shop did not change?** It wrote its own version. **Changed for many** says which ones did.
- **The change was wrong?** **Take it back** under **Changed for many** ends it everywhere.
- **The table has a line to repair?** Nothing was saved. Correct the file and choose it again.

## Which one do I need?

A chain, a franchise or a practice with branches has one website with a page for each location. Head office changes something once and says where. The person of a location works only on what is theirs.

Locations are an add-on that comes with Gesso. Switched off, it shows nothing and does nothing.

When each location has a website of its own, use [One brand, many websites](@/run/brand-network.md) for that. To bring a chain that is online elsewhere, [import it](@/run/import.md#many-locations).

## Start with an example

On the first screen of a new site, choose **More starting points** and then **Several shops**. You get Freewheel, a made-up chain of twelve bicycle shops with a search by town, services with prices, news of single shops and opening hours. Its shops are drafts marked as examples. Write over them, or delete them and bring your own.

On a site that you have already:

1. An owner opens **Settings → Add-ons** and installs **Locations**.
2. **Locations** is in the menu now. Open it and choose **Set up locations**. This makes three content types: locations, services, and news and offers.
3. Make a [layout](@/build/layouts.md#layouts) for the content type of the locations. It is the page of every location.

## Bring your locations

One by one with the button **New …** and the name of one of them, such as **New shop**, or all at once:

1. Open **All facts as a table** and choose **Save as CSV**. The file has a line for each location. With none yet, it has the names of the columns.
2. Fill it in with a spreadsheet and save it as CSV.
3. Choose **Bring a CSV file**. You see what Gesso takes each column for, how many locations the file changes and adds, and which lines have to be repaired. As long as one line has to be repaired, nothing at all is saved. Then choose **Save as drafts**.
4. Choose them in the list and choose **Publish**. The box at the top chooses all, and **Any state** shows only those that are not online yet.

The file may also come from another program. Gesso knows usual names of columns, such as `Store name`, `Street address`, `Zip` or `Phone number`, in English, Portuguese and Spanish. The list above the changes says for each column what it is taken for. Choose there when one is wrong or left out.

A line belongs to the location with the same `web_address`, the last part of its web address, such as `salem-harbour`. Without that column, Gesso makes the web address from the name. Columns that are not in the file stay as they are, and so do locations without a line.

| Column | What to write |
| --- | --- |
| `region` | State or region. Locations with the same one are a group. |
| `groups` | More groups, with semicolons: `Drive-through; At the station` |
| `mon` to `sun` | `09:00-18:00`, or `09:00-12:00, 13:00-18:00` with a break. Empty is closed. |
| `special_hours` | Days with other hours: `2027-12-24 09:00-13:00 Christmas Eve; 2027-12-25 to 2027-12-26 closed` |
| `lat`, `lng` | Where it is, for the search by position. |
| `zone` | Its time zone, like `America/Chicago`. Empty is the one of the website. |

The file holds at most 5,000 lines.

## Make the layout

The layout is one page for all locations, and you see it with a real one. **Shown with** changes which.

- **Write values into a text**: `Come by at {street} in {town}, or call {phone}.` Each page shows its own. When a location has no value for it, that line is left out there, and Gesso names those locations before you publish the layout.
- **Add blocks about the location** from **Add content**: opening hours, address and phone, a map, services and prices, and **Find a location** for a page that lists all of them.
- **Say who decides**, in Build under **Locations** beside the page:

| Setting | What it means |
| --- | --- |
| **Fixed** | Only head office changes it. This is how every part begins. |
| **Free to change** | A location may write its own version of the texts and pictures in it. |
| **Locations may add here** | A box that a location adds sections to. |
| **Shown at** | All locations, all except some, or only some. |

The map is a picture that you choose, with a link to the way there. Nothing on these pages loads from another website.

### The search for a location

**Find a location** lists all of them and has a box for a town, a postcode or a name. Without JavaScript the list is still there. With **Offer to use the position of the visitor**, visitors can sort it by distance. Their browser asks them first, and the position never leaves it.

On the page of a service it lists only the locations that offer it.

## Change something once for many

1. Open **Locations** and choose **Change for many**.
2. **What changes?** An opening time, a phone number or another fact, the price of a service, or a section for the page of each location.
3. **At which locations?** All, all except some, or only some. You can choose groups and single locations.
4. **See what changes** names them and shows the new page of three of them, with a frame around the place that changes. The number on the button counts only locations where something changes.
5. **Publish at 300 locations**.

If the page of the locations shows no such value anywhere, or a location has no value for a name in your text, you read that here first.

These are the same steps for one location and for a thousand. A group stays a group: a shop that opens in Texas next year gets what you changed for Texas.

When a location wrote something else itself, you read how many did. They keep theirs, unless you choose **Replace theirs**.

**Name, time and a trial** has more:

- A begin and an end, on the clock of each location. Nine o'clock is nine in New York and nine in Los Angeles.
- **First a few, all the others later**. When you like it, open **Changed for many** and choose **On all the others too**.

**Changed for many** lists every change, what it says, where it is online and how many locations keep their own version. **Take it back** ends it everywhere. The entries of the locations never changed, so what each of them had is back. A planned change can be edited until it begins, and one that is over can be the start of a new one with **Use it again**. **Home** and the **Calendar** show what is planned.

When you change the price of a service itself while a change for many still sets another one, Gesso says so before you publish, and ends that change there if you want.

Everything that is the same everywhere, such as the layout, a [shared part](@/build/shared-parts.md#the-header-and-the-footer), the menu or a page with legal texts, is one thing already. Edit it once and publish it. To see a new layout at a few locations first, choose **Try the new layout at a few**. It checks the layout like publishing does, and says whose drafts are in it. Publishing the layout for everybody ends the trial.

## Services with exceptions

Write your services once, under **Services**. All locations offer them until you say otherwise.

**Who offers what** is a table of locations and services. Switch a service on or off for one location, or pick several. Choose the name of a service to say it for all: **All locations**, **All except …** or **Only …**. With "all except three", a location that opens later offers it too. The boxes that you change go online together, when you choose **Save and publish**.

When a location does not offer a service any more, it is gone there at once: from its page, its lists, its prices, the search for a location, the choices of its forms, search engines and the list of pages. The address of the service at that location leads to the location.

A choice in a form counts as a service when it has the same name.

## What a location does itself

### Give a person one location

Make a [role](@/run/roles.md) that counts for a part of the site, and choose the location when you invite somebody. That person sees one location, also on a phone: its facts, its sections, its services, and its news and offers. They cannot change its groups or the layout, and drafts of other locations are not shown to them.

If your site asks for [approval](@/run/approval.md#what-needs-an-approval), what they write waits for head office, like every other draft.

### What they can do there

- Change facts, such as opening hours or a photo.
- Write their own version of each part that is **Free to change**. **Use the shared one again** brings yours back.
- Add sections where you allowed it: text, a picture, both, a notice or a button. They have the look of your site.
- Write news and offers that show only at their location.
- Ask for a service to be switched on or off, with a reason and a day.

Under **What locations may do** you choose whether they also have pages of their own, prices of their own and services that only they offer, and whether they have to ask before a service changes.

### Questions to head office

A question waits on **Home** and above the table of services. Approve or decline one, or all of them. Until then nothing changes for visitors. With a day in it, it changes on that day. The location reads your answer.

### What they added

**Added by locations** lists every section, page and own version. **Use for all locations** takes a good section and gives it to everybody.

A change of the layout keeps all of it. If the layout no longer has the place that a section stood in, Gesso names the locations before you publish. The section is kept and not shown until the location moves it or the place is back.

## When a location closes

Take its page off the site, or move the entry to the trash. Rules that name it count without it, and are as before when you restore it. For good is for good: what was said about it is deleted with it. Its address answers that nothing is there. Once it is deleted for good, you can lead visitors from there to your list of locations: write the address under [**Old web addresses**](@/write/google.md) of that page.

## In other languages

Each location, service and layout has its translation like [every other page](@/write/change-a-text.md). Groups, services and changes count in all languages. A fact that somebody translated keeps its translation when head office changes it. A section from **Change for many** shows the same words in every language.

## When your website belongs to a brand

Head office of a [brand network](@/run/brand-network.md) can share the content type of the locations, its layout and the services. The add-on is turned on with them. What head office keeps **Fixed** stays so here too: a fixed service cannot be switched off for one location or get another price, and a fixed fact cannot be changed for many.

## Search engines

Each page of a location describes it as a `LocalBusiness` with its address, hours, position and prices, and the list of pages for search engines has them all.

## How much is published

Gesso makes a page again only when something on it changed. A new opening time of one location makes the page of that location and those below it, whether there are three locations or five thousand.

## Switch it off

An owner removes **Locations** under **Settings → Add-ons**. The entries stay, and their pages keep the values in their texts. Exceptions, changes for many and what locations added are not shown until it is on again.
