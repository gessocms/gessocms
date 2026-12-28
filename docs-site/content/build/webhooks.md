+++
title = "Webhooks"
description = "Gesso tells your program, Slack or Discord when something is published, sent or changed."
weight = 67
[extra]
picture = "A new webhook, with the address that is called and what it tells"
caption = "Tick only what the other side needs."
group = "Most asked for"
+++

1. **Open Settings, then Connections and Webhooks, and choose New webhook**
2. **Enter the address and choose the events**
   To build another website, choose `item.published`, `item.unpublished`, `page.published` and `page.unpublished`.
3. **Copy the secret**
   It is shown once. Your program needs it to [check the signature](#check-the-signature).
4. **Choose Test delivery**
   **Deliveries** shows the answer.

<!-- picture -->

## If it went wrong

- **Nothing arrives.** Open **Deliveries**: it has the answer or the error of each attempt.
- **The address is refused.** It leads into your own network or to this computer. Only public addresses are taken.
- **The signature does not fit.** Compute it over the bytes as they came, not over JSON that was read and written again.
- **A message came twice.** Use `X-Gesso-Delivery` to leave out the second one.

## Messages to Slack and Discord

1. In Slack, add an [incoming webhook](https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/) to a channel. In Discord, open **Edit Channel → Integrations → Webhooks**. Copy the address.
2. Choose **New webhook** in Gesso and paste the address. **What it sends** changes to **A message for Slack** or **A message for Discord**, and back when you replace it with an address of another kind. For another service that takes one of these formats, such as Mattermost, choose it yourself; then it stays. A delivery that was already made keeps its format, also when you send it again.
3. Choose the events, then **Test delivery**. The channel shows “Gesso can write here.”

Each event becomes one or two lines, for example:

> “Spring opening hours” is live.
> https://example.com/spring-opening-hours/

The address follows when the site has one. A form response lists the answers with their labels, a comment and a review their text. A message is cut at 1900 characters. Text from people cannot mention anybody in the channel. The channel keeps what it was sent, so think twice before you send form responses there: deleting a response in Gesso does not delete the message.

These requests have the same headers, retries and log as the ones below. The rest of this section is about the format for programs.

## Events

| Group | Events |
| --- | --- |
| Pages | `page.published`, `page.unpublished`, `page.trashed`, `page.restored`, `page.deleted` |
| Items | `item.created`, `item.updated`, `item.published`, `item.unpublished`, `item.trashed`, `item.restored`, `item.deleted` |
| Drafts and design | `content.updated`, `appearance.updated` |
| Forms | `form.submitted`. Choosing it needs the right to read messages. |
| Reviews | `review.submitted`, `review.approved`, `review.changes_requested`, `review.declined`, `review.withdrawn` |
| Comments | `comment.created`, `comment.resolved`, `comment.reopened` |
| Schedule | `schedule.created`, `schedule.cancelled`, `schedule.stale`, `schedule.failed` |

`content.updated` has the `kind` `part` when a [shared part](@/build/shared-parts.md#make-a-part-of-your-own) was published or taken offline. Every page that shows the part may look different after that. Reviews, comments and schedules of a shared part come with `type` `part` and without a `slug`.

`content.updated` still covers item changes for a webhook that does not subscribe to the matching `item.*` event. A webhook receives each change once. An item that is edited sends `item.updated` with the draft fields that changed. A message that something is public waits for 30 seconds, and is called off when it leaves the site before that. Visitors see nothing until `item.published`, whose `changed` lists what is different on the live site. A webhook that asks only for `item.deleted` hears about an item when it goes to the trash and again when it is deleted for good.

## What is sent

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

## Check the signature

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

## Retries and the delivery log

Deliveries are stored in the database, in the same step as the change that caused them, and wait there until they are sent. A restart of Gesso or an outage on your side does not lose them. The one exception is `content.updated` for a page draft, which is stored right after the change. Any `2xx` answer within 10 seconds counts as delivered. Redirects are not followed. Otherwise Gesso tries again after 10 seconds, 1 minute, 5 minutes, 15 minutes, 1 hour, 2 hours, 4 hours and 8 hours, and then marks the delivery as failed. An endpoint that answers `410 Gone` is not tried again. One slow endpoint does not hold up the others. If many addresses hang while their names are looked up, a delivery waits a few seconds more, and that does not count as an attempt. While a webhook is paused, waiting deliveries stay stored.

**Deliveries** shows the last 100 finished deliveries and everything still waiting, with the status, the response code or error, the number of attempts, the next attempt and the body. **Send again** repeats a finished delivery with the same body.

URLs must use `http` or `https` and resolve to a public address. Private, loopback, link-local and metadata addresses are refused on every attempt.

## Ask how publishing goes

`GET /status` with `site:read` says whether the files of the site have what was published last: `state` is `ok`, `building`, `failed`, or `no_site` before the first publish. A publish answers the same for itself: `url` is where visitors find it, and `siteError` says why they do not see it yet.
