+++
title = "Integrations"
description = "Eleven first-party extensions, signed webhooks, messages to Slack and Discord, zip import, the public content API tester, and AI."
+++

Gesso talks to the outside world in five places: a static export, a public content API, optional AI providers you bring a key for, hosted forms, and webhooks. Blocks and small programs that other people made come in as [add-ons](@/addons.md). Native `.so` plugins will not be added.

## First-party extensions

**Settings → Add-ons → Tools** installs exporters compiled into the binary. They are not a sandbox and they do not run in the visitor's browser as a CMS plugin system. Config is stored per site and applied on the next `gesso publish`.

| Id | Label | Effect |
| --- | --- | --- |
| `reading-time` | Reading time | Estimated minutes after the first heading. |
| `home-link` | Home link | A link to the home page between the site header and the content of every other page. |
| `table-of-contents` | Table of contents | The headings of a page as links, under its first heading. Closed until somebody opens it, unless **Show it open** is on. Not on the home page, nor with fewer than two such headings. No JavaScript. |
| `external-links-noopener` | External links | `rel="noopener noreferrer"` on off-site http(s) links. Optional new tab. |
| `rss-feed` | RSS feed | Writes `/feed.xml` and links it from each document head. |
| `llms-txt` | llms.txt | Publishes `/llms.txt` with pages and optional summaries. |
| `json-ld-article` | JSON-LD Article | schema.org Article in the page head (not executable script). |
| `contact-form` | Contact form | Static HTML form after the content of every page, above the footer. It posts to your HTTPS endpoint. No JavaScript. |
| `brand` | Brand network | One head office and a website for each location, see [One brand, many websites](@/brand-network.md). |
| `publish-stats` | Publish stats | Writes `/analytics.json` with per-page word and heading counts. |

[**Locations**](@/locations.md) is installed in the same place and is more than an exporter: a page for each shop of a chain, and one change for many of them.

What these write into a page takes its font, colors and margins from the theme, and its words from the language of the site. Labels that you change stay as you wrote them.

The address of the contact form is printed in every page, so it must not hold a user name or password. With such an address from an older version, the form is left out until an owner corrects it.

Owners install, enable, disable, and configure them (`GET /api/editor/sites/{id}/extensions` and the install / enable / config routes). Everyone else can read the catalog.

The appearance document says which **shared parts** stand around every page, and holds the **navigation** links and the **theme**. Those also take effect on the next export. See [First site](@/first-site.md#reuse-content-and-style-your-site).

What other people made is under **From others** beside them, see [Add-ons from others](@/addons.md). There is no store, and nothing is downloaded without your click.

## Webhooks

Owners add endpoints under **Settings → Connections → Webhooks** and choose the events each one receives.

### Messages to Slack and Discord

1. In Slack, add an [incoming webhook](https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/) to a channel. In Discord, open **Edit Channel → Integrations → Webhooks**. Copy the address.
2. Choose **New webhook** in Gesso and paste the address. **What it sends** changes to **A message for Slack** or **A message for Discord**, and back when you replace it with an address of another kind. For another service that takes one of these formats, such as Mattermost, choose it yourself; then it stays. A delivery that was already made keeps its format, also when you send it again.
3. Choose the events, then **Test delivery**. The channel shows “Gesso can write here.”

Each event becomes one or two lines, for example:

> “Spring opening hours” is live.
> https://example.com/spring-opening-hours/

The address follows when the site has one. A form response lists the answers with their labels, a comment and a review their text. A message is cut at 1900 characters. Text from people cannot mention anybody in the channel. The channel keeps what it was sent, so think twice before you send form responses there: deleting a response in Gesso does not delete the message.

These requests have the same headers, retries and log as the ones below. The rest of this section is about the format for programs.

| Group | Events |
| --- | --- |
| Pages | `page.published`, `page.unpublished`, `page.trashed`, `page.restored`, `page.deleted` |
| Items | `item.created`, `item.updated`, `item.published`, `item.unpublished`, `item.trashed`, `item.restored`, `item.deleted` |
| Drafts and design | `content.updated`, `appearance.updated` |
| Forms | `form.submitted` |
| Reviews | `review.submitted`, `review.approved`, `review.changes_requested`, `review.declined`, `review.withdrawn` |
| Comments | `comment.created`, `comment.resolved`, `comment.reopened` |
| Schedule | `schedule.created`, `schedule.cancelled`, `schedule.stale`, `schedule.failed` |

`content.updated` has the `kind` `part` when a [shared part](@/editor.md#shared-parts) was published or taken offline. Every page that shows the part may look different after that. Reviews, comments and schedules of a shared part come with `type` `part` and without a `slug`.

`content.updated` still covers item changes for a webhook that does not subscribe to the matching `item.*` event. A webhook receives each change once. An item that is edited sends `item.updated` with the draft fields that changed. A message that something is public waits for 30 seconds, and is called off when it leaves the site before that. Visitors see nothing until `item.published`, whose `changed` lists what is different on the live site. A webhook that asks only for `item.deleted` hears about an item when it goes to the trash and again when it is deleted for good.

### What is sent

A `POST` with a JSON body. `data` says what changed; for an item it lists the changed fields:

```json
{
  "id": "01JZ8Q6M3V9W2D5T7K1R4B8N0C",
  "event": "item.updated",
  "at": 1797949441527,
  "data": {
    "action": "updated",
    "kind": "item",
    "id": "01JZ8Q4F0H6S9X2C5V8B1N3M7K",
    "collectionId": "01JZ8Q2A7D4G1J8L5P2S9V6Y3B",
    "siteId": "01JZ8Q0N5R2T9W6Z3C0F7H4K1M",
    "slug": "opening-hours",
    "title": "Opening hours",
    "status": "published",
    "changed": ["title", "body"]
  }
}
```

| Header | Value |
| --- | --- |
| `X-Gesso-Event` | The event name. |
| `X-Gesso-Delivery` | The `id` of the body. It stays the same when a delivery is retried or sent again, so use it to ignore duplicates. |
| `X-Gesso-Timestamp` | Unix seconds of this attempt. |
| `X-Gesso-Signature` | `t=<timestamp>,v1=<hex>`. HMAC-SHA256 of `<timestamp>.<raw body>` with the signing secret. |
| `X-Gesso-Signature-256` | `sha256=<hex>` over the body alone, for receivers written before the timestamp existed. |

### Check the signature

Compute the HMAC over the raw bytes, compare in constant time, and refuse old timestamps so that a captured request cannot be sent again later:

```js
import { createHmac, timingSafeEqual } from 'node:crypto';

export function verified(header, rawBody, secret) {
  const [, time, given] = /^t=(\d+),v1=([0-9a-f]{64})$/.exec(header ?? '') ?? [];
  if (!time || Math.abs(Date.now() / 1000 - Number(time)) > 300) return false;
  const wanted = createHmac('sha256', secret).update(`${time}.`).update(rawBody).digest();
  return timingSafeEqual(wanted, Buffer.from(given, 'hex'));
}
```

The address is stored encrypted, because the addresses of chat and build services contain a token. The list shows the host and the last four characters. Leave the field as it is to keep the address.

The secret is shown once, when you create the webhook. **Replace secret** makes a new one, and the old one stops working at once.

### Retries and the delivery log

Deliveries are stored in the database, in the same step as the change that caused them, and wait there until they are sent. A restart of Gesso or an outage on your side does not lose them. The one exception is `content.updated` for a page draft, which is stored right after the change. Any `2xx` answer within 10 seconds counts as delivered. Redirects are not followed. Otherwise Gesso tries again after 10 seconds, 1 minute, 5 minutes, 15 minutes, 1 hour, 2 hours, 4 hours and 8 hours, and then marks the delivery as failed. An endpoint that answers `410 Gone` is not tried again. One slow endpoint does not hold up the others. If many addresses hang while their names are looked up, a delivery waits a few seconds more, and that does not count as an attempt. While a webhook is paused, waiting deliveries stay stored.

**Deliveries** shows the last 100 finished deliveries and everything still waiting, with the status, the response code or error, the number of attempts, the next attempt and the body. **Send again** repeats a finished delivery with the same body.

URLs must use `http` or `https` and resolve to a public address. Private, loopback, link-local and metadata addresses are refused on every attempt.

## API testing

**Settings → Connections → Content API** calls the public content API on the current host with `credentials: 'omit'`:

- `GET /api/v1/pages`
- `GET /api/v1/collections`
- `GET /graphql?query={__typename}`

The first 4000 characters of JSON (or an error string) appear in the page. These routes are unauthenticated and never see editor cookies. Full shapes are in the [API reference](@/api.md).

## Zip import

Owners and editors can `POST /api/editor/import` as `multipart/form-data` with a `file` part (a zip, max 20 MiB) and optional `site_id`. HTML and CSS inside the archive become pages, media, and collections. **Remote URLs are not fetched** (fail closed against SSRF). Local images go through the same media pipeline as uploads. At most one import runs at a time.

A paragraph or heading with links, bold text or other inline markup becomes one rich text block, so the words keep their order. Images and buttons inside a paragraph become blocks of their own at the same place. Markup outside the rich text allowlist is removed and its text stays.

The JSON report lists created `pages`, `collections`, `media`, and `warnings` (`element`, `css`, `asset`, `remote`, `collection`, `link`). Duplicate slugs return 409.

## AI

The AI tab is a bring-your-own-key prompt box. See [AI](@/ai.md). Keys are [encrypted at rest](@/security.md#secrets-at-rest). Outbound calls go only to the official host for `openai`, `anthropic`, `google`, `mistral`, `groq`, or `xai`, after DNS is checked against an allowlist. Proposals are never applied until you keep them.

## Headless consumers

Published pages and collections are available without a session:

```sh
curl -sS http://localhost:4848/api/v1/pages
curl -sS -H 'Content-Type: application/json' \
  -d '{"query":"{ pages { items { slug title } } }"}' \
  http://localhost:4848/graphql
```

Site selection, pagination, and filters: [API](@/api.md). To read drafts, write and publish from a program, make a key for the [management API](@/management-api.md). [A site with Astro](@/astro.md) shows a website of its own that uses both.
