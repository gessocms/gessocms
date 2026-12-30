+++
title = "Ask for approval before publishing"
description = "With one switch, nothing goes online before a second person agreed."
weight = 46
[extra]
picture = "The switch that requires approval, under Site in the settings"
caption = "Drafts, uploads and comments stay free."
group = "People and access"
+++

1. **Give a second person the right to approve**
   Owners, editors and reviewers have it. Nobody approves their own change.
2. **Open Settings, then Site**
   Turn on **Require approval before publishing**.

<!-- picture -->

3. **Tell the team**
   Whoever writes without publishing finds **Send for review** in the place of **Publish**. For everybody else it is in the panel that **Publish** opens. [Have a change approved](@/write/review.md) says the rest.

## How an approval works

1. Anyone who can edit chooses **Send for review**. For a page it opens the publish panel, with room for a note. An item is sent at once. To choose who looks at it, name a day or write something, open the arrow beside the button and choose **Send with a note or to somebody…**.
2. Someone else with the approve permission opens the draft from **Home**. A bar below the text says what changes and names every new address outside the site. **See what changed** shows it before and after. They choose **Approve**, **Approve and publish** or **Ask for changes**.
3. A person who can publish publishes or schedules the approved draft.

An approval belongs to the exact content that was reviewed. Any later change, including SEO edits and image replacements, makes it invalid, and the draft needs another review. If you submitted the draft, or edited it since it was last approved, you cannot approve it. The bar and the panel say why.

If the site does not ask for approval every time, a review is about one version: when that is published, it is over.

Whoever sends a draft can choose the reviewers and the day it is needed by. Only those people find it on **Home** then. Anybody else who can approve may still decide it, for example from the calendar.

A [release](@/write/releases.md#what-can-be-in-a-release) has one review for all of its drafts and changes, with the same rules: whoever sent it or edited something in it cannot approve it.

**What happened so far** in the panel lists every submission and decision with its note.

## Emergencies

An owner can skip a required approval. The editor asks for a reason, and the audit log records who did it, when, from which address, what was changed and why. Nobody else can do this. Over the API, send the reason in the `X-Gesso-Approval-Bypass` header, see [The API of the editor](@/build/editor-api.md#approval-policy).

If you work alone, leave the setting off. You can still ask for a review of a single page from the publish panel; see [Have a change approved](@/write/review.md#the-rules).

## If it went wrong

- **Nothing can be published any more?** You work alone, and nobody can approve. An owner switches it off in the same place.
- **An approval does not count any more?** The draft was changed after it.
- **A planned page did not go online?** Nobody had approved it by then.

## What needs an approval

Owners turn this on under **Settings → Site → Require approval before publishing**. While it is on, a change that visitors would notice needs a second person's approval:

- publishing, scheduling and unpublishing a page or a content type item, the day it goes offline, and choosing the home page
- the first **Put your site online**, and the place in the menu that a page gets when it is published
- the order of a list that visitors see
- the menu, the footer and the forms in your other languages
- a change for many locations, who offers what, a yes to a question of a location, and trying a new layout at a few of them
- moving a published page or item to the trash
- changing a content type or its fields where visitors see it, while it has published items, and deleting either. That is the name, address, template, title field, order and feed of the content type, and the key, type and choices of a field. The names and the order of the fields count too while the pages use the built-in layout, which prints them
- changing the design (colors and fonts, menu, header, footer, shared parts around every page). Your own details from **Put your site online** count too once visitors can open the site, when they replace something in the header or footer. They also ask for **May change the design** then
- taking back an import of which visitors see something, whoever published that, and going on with it after a stop. If the setting is turned on while an import is taken back, that stops and has to be asked for again
- creating a form, and opening or closing one
- deleting a file that is shown on the live site, and the description of a picture there

Whoever may edit can send each of these for review, except for taking an import back, which needs the right to change content types. Only the changes below are open to owners alone, so there is nobody to ask. While the setting is on, an owner has to give a reason for them, which the audit log keeps:

- the site name, the public address, the language and the time zone
- installing, enabling, disabling and removing a plugin, and the settings of an enabled one
- installing, updating and removing an add-on, and what its program may do, while visitors see something of it
- the bot check, the response limit and the allowed origins of an open form, and deleting an open form
- the analytics services, and page view counting

These stay free, because visitors do not notice them: drafts, uploads, comments, saved versions, content types that have nothing published (their feed appears with the first item that is approved), help texts and rules for writers, the mail and retention settings of a form, people and roles, webhooks, deploy hosts, backups, and updating the live site with what is already published. Owners can also switch the setting itself off. The audit log records that.

The server enforces the rule, so it also covers templates, AI suggestions, imports, restored versions, scheduled releases and direct API calls.

## Changes that have no draft

The appearance, forms, the home page, an end date, the order of a list, a change for many locations, unpublishing and deleting take effect at once, so there is no draft to approve. The same goes for an item that an API client writes as a whole. Putting back what was online before needs no second approval, also when [a promotion is taken back](@/build/staging.md#take-it-back): exactly that was public already. The audit log says who did it.

When you try such a change, Gesso offers **Send for review** and stores the change as a request. **Choose who looks at it, and by when** is there, as for a draft. The request waits on the **Home** of those you chose, or of everyone who can approve it. It opens with each difference side by side and, where pages change, with those pages as they will look. For a change at many locations, the reviewer reads the same as you did: how many it reaches, which of them have something of their own, and what becomes of that. Approving applies the change in the same step.

The reviewer can also choose **Ask for changes** and write what should change. You find that on **Home**. **Correct it** or **Change it** leads back to where you made the change, and **Leave it** ends it. Where Gesso still has all that you sent, **Send it again as it is** asks once more. A request for the same thing takes the place of your first one. When you ask for another part of it, such as the description after the name, both wait and are decided one by one. A request changes only what it names: what a colleague wrote in other fields of the same item stays in the draft, and the request says whose text goes online with it. If it writes something else where a colleague has text that nobody has published, it shows that text and names the colleague. An approval counts for what the reviewer saw. Gesso makes the change on trial and compares all that it does with what it did when you asked: which values are lost with a new type of a field, which locations get a price, which drafts go online. The same goes for deleting a field or an item: which values go, and what points at the item. If any of that is something else now, the request is out of date and nothing is overwritten. The reviewer chooses **Send it back**, and you can send it again. If nobody else could approve a request, it says so. An owner can then make the change themselves and give the reason. A request to open a form shows everything visitors would get: the fields, the bot check, the response limit and the allowed origins.

The change is applied with the combined rights of the two people: the person who asked or the person who approves must be allowed to make it directly. A Reviewer can approve an item change that an Editor asked for. When a Contributor asked, an Editor or an Owner has to approve.

For the appearance there is one line to remember: **the menu is content, everything else is design.** A request that changes only the menu needs one person of the two who may publish, so any Editor can approve it, and a Reviewer can when an Editor asked. As soon as a request also touches the colors, fonts, header, footer or shared parts, one of the two has to be somebody who [may change the design](@/run/roles.md#may-change-the-design).
