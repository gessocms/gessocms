+++
title = "Who may do what"
description = "Five roles, a tick for the design, and roles of your own for a part of the site."
weight = 45
[extra]
picture = "A role of your own that may write"
caption = "The place is chosen for each person who gets the role."
group = "People and access"
+++

| Role | Can |
| --- | --- |
| **Owner** | Everything, including people, site settings, form responses, mail, webhooks, plugins, deploys, backups, the audit log and permanent deletion. |
| **Editor** | Edit content and design, publish, schedule, review, comment, and manage media and content types. |
| **Contributor** | Edit drafts, upload media, comment, and send changes for review. Cannot publish or delete. |
| **Reviewer** | Comment and decide reviews. Cannot edit. |
| **Viewer** | Read the editor, comments, the media library and **Home**. Can mark their own notifications read. |

Choose the role when you [invite somebody](@/run/team.md), or change it beside their name.

## Make a role for a part of the site

1. **Open Settings, then People, and Roles of your own**
2. **Name the role and tick what it may do**
3. **Say where it counts**
   On the whole site, or in a part that you choose for each person.

<!-- picture -->

4. **Save, and give it to somebody**

## If it went wrong

- **Somebody misses a screen.** The role does not have the right for it, and Gesso hides what a person cannot use. The table below says what each right is for.
- **A role cannot be deleted.** Somebody has it, or a group gives it.
- **You cannot change an owner.** There is always at least one, and only owners change owners.

## All rights

A role is a set of named permissions. The server checks the permission on every request, and the editor hides what a person cannot do.

| Permission | Owner | Editor | Contributor | Reviewer | Viewer |
| --- | --- | --- | --- | --- | --- |
| Edit drafts, upload media | yes | yes | yes | | |
| Comment | yes | yes | yes | yes | |
| Share a draft with a [preview link](@/write/show-a-draft.md#what-you-can-choose) | yes | yes | yes | | |
| Share the whole draft site | yes | yes | | | |
| Publish, schedule, unpublish pages and items | yes | yes | | | |
| Decide a review | yes | yes | | yes | |
| Change the menu | yes | yes | | | |
| Change the design: styles and structure of a page, colors, fonts, header, footer, new shared parts, layouts, content types and fields; import | yes | [if an owner allows it](#may-change-the-design) | | | |
| Move pages and items to the trash; delete media and saved versions | yes | yes | | | |
| Delete a page or an item for good | yes | | | | |
| Read, download and delete form messages | yes | [if an owner allows it](#may-read-form-messages) | | | |
| Manage the team | yes | | | | |
| Manage settings: mail, webhooks, plugins, deploys, backups, audit log | yes | | | | |
| Publish without a required approval | yes | | | | |

## May read form messages

An owner decides for each editor whether they **May read form messages**, under **Settings → People** and when inviting somebody. It starts switched off. With it, **Messages** is in their menu, and they can read, download and delete what visitors sent, and ask for a mail when something arrives. Where the messages are sent, and deleting a form, stays with owners. Without it, **Messages** is not in the menu.

A role of your own can hold the settings without the messages. Then a delivery of a [webhook](@/build/webhooks.md) does not show what visitors wrote, and only somebody who may read messages can have them sent to another address or webhook. Whoever sets up the mail server of the site handles all of its mail, so give the settings to people you trust with that.

## May change the design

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

## Roles of your own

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
- **What is about the whole site** is not for them: statistics, the export, the import, the menu, the home page, forms and their messages, [releases](@/write/releases.md#what-can-be-in-a-release), and connections with [apps for AI](@/write/claude.md) and [keys for the API](@/build/write-api.md). A key that somebody made before they got such a role stops working. A role with one of the permissions for content types, the look of the site, messages, people or settings can only count on the whole site.
- **In other languages** a page has an address of its own, so each language is a part of its own too: choose `branches/austin` and `pt/branches/austin` for somebody who works on both. For a translator choose the folder of the language, `pt`. They read every original beside its translation, also a draft, and cannot change it. Items belong to their content type in every language. Shared parts and page designs are translated by people of the whole site.
- When a draft of theirs needs something that is not published and not theirs, Gesso says so, and somebody else has to publish that first.

Nobody can give more than they have. Somebody who may manage people, but is no owner, can give roles whose permissions they hold themselves, and cannot change, remove or reset anybody who may do more. Only owners make and change roles. There is always at least one owner. A role that somebody has, or that a group of your [identity provider](@/run/identity-provider.md#roles-by-group) gives, cannot be deleted. Changing a role counts from the next click of the people who have it, and the audit log keeps who changed what.
