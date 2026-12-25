+++
title = "Roles & review"
description = "Named permissions, required approval, review requests, notifications, email, and the audit log."
+++

This page is about who may do what, how a change gets approved before it goes live, and how you find out later what happened. Accounts, passwords and invites are in [Auth & team](@/auth.md).

## Roles and permissions

A role is a set of named permissions. The server checks the permission on every request, and the editor hides what a person cannot do.

| Permission | Owner | Editor | Contributor | Reviewer | Viewer |
| --- | --- | --- | --- | --- | --- |
| Edit drafts, upload media | yes | yes | yes | | |
| Comment | yes | yes | yes | yes | |
| Share a draft with a [preview link](@/editor.md#share-a-draft) | yes | yes | yes | | |
| Share the whole draft site | yes | yes | | | |
| Publish, schedule, unpublish pages and items | yes | yes | | | |
| Decide a review | yes | yes | | yes | |
| Change the menu | yes | yes | | | |
| Change the design: styles and structure of a page, colors, fonts, header, footer, new shared parts, layouts, content types and fields; import | yes | [if an owner allows it](#may-change-the-design) | | | |
| Move pages and items to the trash; delete media and saved versions | yes | yes | | | |
| Delete a page or an item for good | yes | | | | |
| Read, download and delete form messages | yes | | | | |
| Manage the team | yes | | | | |
| Manage settings: mail, webhooks, plugins, deploys, backups, audit log | yes | | | | |
| Publish without a required approval | yes | | | | |

### May change the design

An owner decides for each editor whether they **May change the design**, under **Settings → People** and when inviting somebody. Editors from before this setting have it. New invitations start without it.

An editor without it writes, publishes and changes the menu. Gesso does not show them the screens for colors, content types and fields, nor **Build**, and the server refuses changes to the design and to content types.

On a page, editors without it and Contributors can:

- change words, links, pictures and their descriptions, and format words
- add a text, a heading, a picture or a button as every new one looks, and a ready-made section
- add a copy of a block beside it, with other words.
- change the order of blocks within the same box
- remove such a plain block, a whole section, or a block with one like it beside it
- undo, restore a version and go back to what is live, because the page looked like that before

Everything else on a page asks for **May change the design**: styles, the level of a heading, what a list shows, boxes, embeds, moving a block into another box, and rows of a table with different numbers of cells. The server checks it for every way to write a page, also for the API, imports and suggestions. A suggestion of the AI or of an agent may hold such a change. Then somebody who may change the design has to keep it.

Before this version, a Contributor and an editor without the setting could change styles through the API. The server refuses that now.

**Contributor** suits a writer or a client who prepares changes that somebody else puts live. **Reviewer** suits a person who reads, comments and approves but should not change the content. Owner, Editor and Viewer can do what they could before these roles existed, with two exceptions: deleting a page for good is now owner-only, and so are the mail, Turnstile and origin settings of a form.

### Roles of your own

Owners can make roles beside these five, under **Settings → People → Roles of your own**: for example a branch manager who writes and publishes, but only for one branch. A role has a name, the permissions that you choose, and a place where it counts:

| Where it counts | |
| --- | --- |
| On the whole site | Every page and every item. |
| In a part that you choose for each person | One role for all branch managers. You choose the branch when you invite somebody, and can change it beside their name. |
| In the same part for everybody with this role | A team that shares some pages and content types. |

A part of the site is any mix of:

- a page with every page below it, by its address. New pages below it belong to it, and a page that moves away does not any more
- a single page
- a whole content type, also with items that are written later
- a single item

What somebody can do with a role for a part of the site:

- **Their part** works as usual, as far as the permissions go: drafts, comments, reviews, history, the calendar, search, preview links and suggestions.
- **Everything else** they see as visitors do. Lists, search, notifications and activity leave out drafts from elsewhere. The media library, the menu, the design, the names of content types and templates can be read, because a page needs them.
- **What is about the whole site** is not for them: statistics, the export, the import, the menu, the home page, forms and their messages, [releases](@/editor.md#releases), and connections with [AI apps](@/ai-apps.md) and [API keys](@/management-api.md). A key that somebody made before they got such a role stops working. A role with one of the permissions for content types, the look of the site, messages, people or settings can only count on the whole site.
- **In other languages** a page has an address of its own, so each language is a part of its own too: choose `branches/austin` and `pt/branches/austin` for somebody who works on both. For a translator choose the folder of the language, `pt`. They read every original beside its translation, also a draft, and cannot change it. Items belong to their content type in every language. Shared parts and page designs are translated by people of the whole site.
- When a draft of theirs needs something that is not published and not theirs, Gesso says so, and somebody else has to publish that first.

Nobody can give more than they have. Somebody who may manage people, but is no owner, can give roles whose permissions they hold themselves, and cannot change, remove or reset anybody who may do more. Only owners make and change roles. There is always at least one owner. A role that somebody has, or that a group of your [identity provider](@/auth.md#roles-by-group) gives, cannot be deleted. Changing a role counts from the next click of the people who have it, and the audit log keeps who changed what.

## Require approval before publishing

Owners turn this on under **Settings → Site → Require approval before publishing**. While it is on, a change that visitors would notice needs a second person's approval:

- publishing, scheduling and unpublishing a page or a content type item, and choosing the home page
- moving a published page or item to the trash
- changing a content type or its fields where visitors see it, while it has published items, and deleting either. That is the name, address, template, title field, order and feed of the content type, and the key, type and choices of a field. The names and the order of the fields count too while the pages use the built-in layout, which prints them
- changing the design (colors and fonts, menu, header, footer, shared parts around every page). Your own details from **Put your site online** count too once visitors can open the site, when they replace something in the header or footer. They also ask for **May change the design** then
- taking back an import of which visitors see something, whoever published that, and going on with it after a stop. If the setting is turned on while an import is taken back, that stops and has to be asked for again
- creating a form, and opening or closing one
- deleting a file that is shown on the live site

Some changes are open to owners only, so there is nobody to ask. While the setting is on, an owner has to give a reason for them, which the audit log keeps:

- the site name, the public address, the language and the time zone
- installing, enabling, disabling and removing a plugin, and the settings of an enabled one
- installing, updating and removing an add-on, and what its program may do, while visitors see something of it
- the bot check, the response limit and the allowed origins of an open form, and deleting an open form
- the analytics services, and page view counting
- the description of a picture in the media library, while the live site shows that picture

These stay free, because visitors do not notice them: drafts, uploads, comments, saved versions, content types that have nothing published (their feed appears with the first item that is approved), help texts and rules for writers, the mail and retention settings of a form, people and roles, webhooks, deploy hosts, backups, and updating the live site with what is already published. Owners can also switch the setting itself off. The audit log records that.

The server enforces the rule, so it also covers templates, AI suggestions, imports, restored versions, scheduled releases and direct API calls.

### How an approval works

1. Anyone who can edit chooses **Send for review**. For a page it opens the publish panel, with room for a note. An item is sent at once. To tell the reviewer something, open the arrow beside the button and choose **Send with a note…**.
2. Someone else with the approve permission opens the draft from **Home**. A bar below the text says what changes and names every new address outside the site. **See what changed** shows it before and after. They choose **Approve**, **Approve and publish** or **Ask for changes**.
3. A person who can publish publishes or schedules the approved draft.

An approval belongs to the exact content that was reviewed. Any later change, including SEO edits and image replacements, makes it invalid, and the draft needs another review. If you submitted the draft, or edited it since it was last approved, you cannot approve it. The bar and the panel say why.

If the site does not ask for approval every time, a review is about one version: when that is published, it is over.

Whoever sends a draft can choose the reviewers and the day it is needed by. Only those people find it on **Home** then. Anybody else who can approve may still decide it, for example from the calendar.

A [release](@/editor.md#releases) has one review for all of its drafts and changes, with the same rules: whoever sent it or edited something in it cannot approve it.

**What happened so far** in the panel lists every submission and decision with its note.

### Changes that have no draft

The appearance, forms, the home page, unpublishing and deleting take effect at once, so there is no draft to approve. The same goes for an item that an API client writes as a whole. Putting back what was online a moment ago needs no second approval: exactly that was public already. The audit log says who did it.

When you try such a change, Gesso offers **Send for review** and stores the change as a request. It waits on the **Home** of everyone who can approve it, and opens with each difference side by side. Approving applies the change in the same step. A request changes only what it names: what a colleague wrote in other fields of the same item stays in the draft, and the request says whose text goes online with it. If it writes something else where a colleague has text that nobody has published, it shows that text and names the colleague. If the content changed in the meantime, the request turns stale and nothing is overwritten. A request to open a form shows everything visitors would get: the fields, the bot check, the response limit and the allowed origins.

The change is applied with the combined rights of the two people: the person who asked or the person who approves must be allowed to make it directly. A Reviewer can approve an item change that an Editor asked for. When a Contributor asked, an Editor or an Owner has to approve.

For the appearance there is one line to remember: **the menu is content, everything else is design.** A request that changes only the menu needs one person of the two who may publish, so any Editor can approve it, and a Reviewer can when an Editor asked. As soon as a request also touches the colors, fonts, header, footer or shared parts, one of the two has to be somebody who [may change the design](#may-change-the-design).

### Emergencies

An owner can skip a required approval. The editor asks for a reason, and the audit log records who did it, when, from which address, what was changed and why. Nobody else can do this. Over the API, send the reason in the `X-Gesso-Approval-Bypass` header, see [API](@/api.md#approval-policy).

If you work alone, leave the setting off. You can still ask for a review of a single page from the publish panel; see [Editor](@/editor.md#editorial-review).

## Notifications

**Home** and the bell show comments, replies, mentions, reviews, and what goes online or offline on a day. Write `@` and a name in a comment to mention a person: the arrow keys go through the suggestions, and Enter or Tab takes one.

The person who planned a day hears about it when it is published, when somebody cancels it, when nobody approved it in time, and when it fails. So it is when a [backup is restored](@/operations.md) and the planned time has passed since. The reason is in the notification, in the publish panel and in the audit log.

### Email

Email is off until an owner sets it up under **Settings → Connections → Mail**, with an SMTP server or a Resend API key. **Send a test to me** checks the settings. Messages wait in a queue. A failed message is tried again after 1 minute, 5 minutes, 30 minutes, 2 hours and 6 hours, and is then listed under **Delivery** with the error for 30 days. What no longer applies when its turn comes is dropped: the member has left or may not see it any more, the page is in the trash, the review was decided.

Each person chooses under **Account → Email notifications** what to receive: mentions, comments, reviews and scheduled pages. These are on by default, but nobody gets mail before the owner enables it. Owners can add a message for each new form response, which is off by default. That message names the form and does not contain the answers.

Comments of guests with a [preview link](@/editor.md#share-a-draft) come at most once an hour for each site: the first at once, and those of the next hour together, with what you have read in the editor left out.

Whoever runs the server can set up mail for it once, with [`GESSO_MAIL_FROM`](@/deploy.md#mail-of-the-server). Then mail works without any settings here, and **The mail of this server** is what **Send with** says. Choose SMTP or Resend to use your own, or turn mail off for this site. What you enter for the site always comes first.

The mail server of a site has to be a public host: a private, loopback or link-local address is refused. The one of the whole server may be on the same machine.

## Audit log

**Settings → Activity → Audit log** is for owners. It lists sign-ins and failed sign-ins, password and passkey changes, invites and role changes, every change to content, publishing and scheduling, reviews and skipped approvals, settings, webhooks, plugins, deploys, backups, and exports of the site, form responses and the log itself.

Suggested changes and undone edits of page drafts are left out at first; **Show undone edits and AI suggestions** adds them. Filter by category, person, date and text. **Export CSV** writes the filtered rows, up to 50,000. Each entry has the time, the person, what was affected, the client address and a detail. For a setting, a name, an address or a role the detail has the old and the new value: `public address from "https://one.example" to "https://two.example"`. Form, mail and appearance changes name what changed without the values, because some of those are secrets or mail addresses. Behind a proxy, set `GESSO_TRUSTED_PROXY` or every entry shows the address of the proxy.

The editor saves a draft every few seconds. All saves by one person to one page in a sitting are one entry, with the number of saves and the time of the first and the last. A new entry starts after a pause of 30 minutes, from another address, and after anything else that happens to the page, such as a review or a publish.

Entries keep the name of a person or page after it is deleted. Repeated failed sign-ins from one address are one entry too. Apart from entries that still count, Gesso never edits an entry.

**Keep entries** below the list says how long. It is forever at first. With a time from 30 days to 10 years, Gesso deletes older entries once a day, and the change of that time is an entry itself. No route deletes single ones. A person with write access to the database file can, so copy the export elsewhere if you need proof against the server's own administrator.
