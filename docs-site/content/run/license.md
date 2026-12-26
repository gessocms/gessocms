+++
title = "Questions about the license"
description = "What is meant for the sites you make, for clients, and when you change Gesso. Not reviewed by a lawyer yet."
weight = 64
[extra]
group = "The server"
+++

> **Draft, for legal review.** No lawyer has read this. It says what is meant, is not legal advice, and does not change the [license](https://github.com/gessocms/gessocms/blob/main/LICENSE). Do not rely on it for a decision that costs money.

Gesso is under the GNU Affero General Public License, version 3 only (AGPL-3.0-only).

## Do the sites I make fall under it?

No. Your texts, pictures and designs are yours, and so are the pages that Gesso writes from them. A published page has small pieces of Gesso in it: the base stylesheet, and the markup of blocks and starting points. They are not meant to put any condition on your site.

*Open for the lawyer: whether this needs a written exception.*

## May I run Gesso for clients and charge for it?

Yes. If you run it unchanged, you owe nobody anything: no fee, and no notice on the site.

## What if I change Gesso?

If other people use your changed version over a network, such as clients who sign in to its editor, offer them its source code. **Account** has a link for that, and you set where it leads with [`GESSO_SOURCE_URL`](@/run/settings.md). If only you use it, nothing changes for you.

*Open for the lawyer: whether visitors of a site use the program in this sense when Gesso itself serves the pages, forms and search.*

## Are my designs and templates mine?

Yes. They are content, like your texts. The starting points that come with Gesso are part of Gesso.

## And programs that use the API?

A program that talks to Gesso over its APIs or gets its webhooks is a work of its own, with any license you like. The [client for TypeScript](@/build/write-api.md#typescript) is under the MIT license.

## And add-ons?

Each add-on names its license in its file. Which licenses the program of an add-on can have is not decided yet. See [Write an extension](@/build/extension.md#the-license).

*Open for the lawyer: whether the program of an add-on is a work of its own.*

## Can I get another license?

No. Everybody who contributed keeps the rights to their work, and there is no agreement that would let anybody sell another license.

The draft with all questions for the lawyer is [`docs/LICENSE_FAQ.md`](https://github.com/gessocms/gessocms/blob/main/docs/LICENSE_FAQ.md).
