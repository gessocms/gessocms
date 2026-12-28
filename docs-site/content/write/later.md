+++
title = "Publish on a day you choose"
description = "Pick a day and a time. Gesso puts it online then, also when nobody is signed in."
weight = 17
[extra]
picture = "The publish panel with a day and a time chosen, and the button Schedule"
caption = "The time is that of the site, and the panel names its time zone."
group = "Publishing"
+++

1. **Open the page and choose Publish**
   For a post, open the arrow beside **Publish** and choose **Publish on a day you choose…**.
2. **Choose the day and the time**
   Under **When**, choose **On a day you choose**.

<!-- picture -->

3. **Choose Schedule**
   The label at the top says when it goes online.

To change the time, open the panel again. **Take it off the schedule** ends the plan.

If you go on writing after that, the planned text stays as it was. A yellow line says so. **Use this version at the planned time** takes what is there now, for the same time.

## If you write on after that

A plan holds the text as it was when you pressed **Schedule**. What you change later waits: the label says **without later edits**. Press **Schedule** again to take the changes along.

## Take something offline on a day

**End date and release** has a day on which a page or an item goes offline by itself. It is in the publish panel, and in the “…” menu of a page or an item that is online and has nothing to publish. A day that you typed is taken along when you select **Publish** or **Schedule**. The draft stays. **Leave it online** takes the day back. A page that is still in use elsewhere, such as the home page, does not go offline, and the person who chose the day reads why.

## See and move what is planned

Open **Calendar** above the list of your posts to see the pages and items that go online by themselves, in the [time zone of the site](@/run/site-settings.md#time-zone). It shows days on which something goes offline and [releases](@/write/releases.md#what-can-be-in-a-release) too. What went online is there as well: a post on its publication date, a page on the day it was last published. A review that somebody wants by a day stands on that day. Select a day to see all of it.

Drag something to another day to move it, or open its day and choose **Move**, which works with the keyboard and takes another time as well. It keeps its time on the clock of the site, and **Undo** puts it back. What was planned together moves together. If somebody has changed the plan since you loaded the calendar, nothing moves and you see the new one.

The **Waiting for review** list covers the site across all dates, with the day each review is needed by. Select a title there to open the review.

## If it went wrong

- **It did not go online?** Whoever planned it gets the reason on **Home**. Often nobody had approved it by then, or the person who planned it may not publish any more.
- **The server was switched off at that time?** The page goes online when it runs again.
- **The time is wrong by some hours?** Check the [time zone of the site](@/run/site-settings.md#time-zone).

## Good to know

To publish later, choose **On a day you choose** in the publish panel, pick the day and time and the drafts that go out with the page, and select **Schedule**. Open the panel again to change the time or choose **Take it off the schedule**. **Pages** has a **Scheduled** filter, and content types have a **Scheduled** tab. Publishing now, unpublishing and the trash end the plan. Gesso says so before, and who planned it. If you then put the old version back online, the plan is there again.

The server stores the schedule and checks for due pages while running. If it was offline, eligible overdue pages publish after restart. A plan holds the text as it was when you pressed **Schedule**. Whatever changes the draft later, whether you type, undo, restore a version or a colleague edits, waits there: the page says **without later edits**. Press **Schedule** again to take those along. When the draft says the same as the plan again, the page stops saying it. When the page needs an approval, the approved text goes online, and nothing if there is none by then. The person who scheduled it is told why, and can choose **Keep the time** or another time. That person must still have publishing permission. Whatever goes online on a day updates the live snapshot and rebuild the static site Gesso serves at `/`.
