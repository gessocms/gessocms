+++
title = "Management API reference"
description = "Every path, parameter, body and answer of the API that writes, made from its OpenAPI 3.1 document."
weight = 81
[extra]
group = "Programs"
+++

Reads and writes drafts, publishes them, and looks after collections, files, the menu and old addresses. Every request carries a key as `Authorization: Bearer gso_…`; a person makes it in the editor under Settings, Connections, API keys. A key can do what it was given and what its person may do, and the checks, approvals and history are those of the editor.

This page is made from the OpenAPI 3.1 document that every Gesso serves at `/api/v1/manage/openapi.json`. Keys, revisions and errors are explained with examples in [Write through the API](@/build/write-api.md).

## Paths

### Whose key this is

`GET /api/v1/manage`

The site, and what the key may do now. Any key may ask.

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Me](#me) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### List collections

`GET /api/v1/manage/collections`

All of them with their fields. Needs `schema:read`.

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Collection](#collection) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Make a collection

`POST /api/v1/manage/collections`

It begins with the field `title`. Needs `schema:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `description` (optional) | string |  |
| `name` | string |  |
| `pages` (optional) | boolean | Whether to make pages that show its items. |
| `route` (optional) | string or null | First part of the addresses of its items. |
| `singularName` (optional) | string |  |
| `slug` (optional) | string | Made from the name when it is missing. |

| Status | Answer |
| --- | --- |
| 201 | Made. `data`: [Collection](#collection) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Delete a collection

`DELETE /api/v1/manage/collections/{collection}`

For good, with its items. Refused while something shows it. Needs `schema:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Read a collection

`GET /api/v1/manage/collections/{collection}`

With its fields. Needs `schema:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Collection](#collection) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Change a collection

`PATCH /api/v1/manage/collections/{collection}`

What is missing stays. Needs `schema:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `description` (optional) | string |  |
| `name` (optional) | string |  |
| `route` (optional) | string or null | First part of the addresses of its items. |
| `settings` (optional) | object | `sort`, `feed`, `feedFull`, `seo` and `publicApi`, all of them. |
| `singularName` (optional) | string |  |
| `slug` (optional) | string |  |
| `titleField` (optional) | string or null | Key of the field that names an item. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Collection](#collection) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Add a field

`POST /api/v1/manage/collections/{collection}/fields`

At the end, unless a position is given. Needs `schema:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `help` (optional) | string |  |
| `key` (optional) | string | Its name in `data`. Made from the name when it is missing. |
| `name` | string |  |
| `options` (optional) | [FieldOptions](#fieldoptions) |  |
| `position` (optional) | integer |  |
| `required` (optional) | boolean |  |
| `type` (optional) | string | What it holds. A text when it is missing. |

| Status | Answer |
| --- | --- |
| 201 | Made. `data`: [Field](#field) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Delete a field

`DELETE /api/v1/manage/collections/{collection}/fields/{field}`

Its values go with it. Refused while a page shows it. Needs `schema:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `field` | path | Id or key of the field. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Change a field

`PATCH /api/v1/manage/collections/{collection}/fields/{field}`

What is missing stays. A change that would lose values is refused until `acceptLoss` says that it may. Needs `schema:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `field` | path | Id or key of the field. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `acceptLoss` (optional) | boolean | Go on although values are lost. |
| `help` (optional) | string |  |
| `key` (optional) | string | Its name in `data`. Made from the name when it is missing. |
| `name` (optional) | string |  |
| `options` (optional) | [FieldOptions](#fieldoptions) |  |
| `position` (optional) | integer |  |
| `required` (optional) | boolean |  |
| `type` (optional) | string | What it holds. A text when it is missing. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Field](#field) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### List items

`GET /api/v1/manage/collections/{collection}/items`

Drafts and what is online, newest first unless sorted. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `limit` | query | Entries in one answer. 1 to 100, otherwise 20. |
| `cursor` | query | `nextCursor` of the answer before. |
| `q` | query | Words to look for. |
| `state` | query | Only items in this state. `live` is `published` and `changed` together. |
| `sort` | query | `slug`, `title`, `createdAt`, `updatedAt`, `publishedAt` or the key of a field, with `-` in front for the other way round. |
| `filter` | query | `filter[price][gte]=10`. Compares with `eq`, `ne`, `contains`, `lt`, `lte`, `gt`, `gte`, `empty` or `not_empty`; without one it is `eq`. Several have to match together. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Make an item

`POST /api/v1/manage/collections/{collection}/items`

A draft. Values that are missing can be added later, wrong ones are refused. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `data` (optional) | object | Values by the keys of the fields. |
| `seo` (optional) | [ItemSeo](#itemseo) |  |
| `slug` (optional) | string | Made from the title when it is missing. |

| Status | Answer |
| --- | --- |
| 201 | Made. `data`: [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Move an item to the trash

`DELETE /api/v1/manage/collections/{collection}/items/{item}`

It can come back. What is online leaves it, which needs `content:publish` too. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `detach` | query | `true` takes the item out of the fields of others that point to it, instead of refusing. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Read an item

`GET /api/v1/manage/collections/{collection}/items/{item}`

Its draft. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Change an item

`PATCH /api/v1/manage/collections/{collection}/items/{item}`

Its draft. Fields that are missing stay, `null` empties one. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `data` (optional) | object | Values to change, by the keys of the fields. |
| `seo` (optional) | [ItemSeo](#itemseo) |  |
| `slug` (optional) | string |  |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Check an item before publishing

`GET /api/v1/manage/collections/{collection}/items/{item}/checks`

The same checks as in the editor. `stop` stops publishing. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Checks](#checks) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Publish an item

`POST /api/v1/manage/collections/{collection}/items/{item}/publish`

Puts the draft online. Refused while a check blocks it or an approval is missing. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `seen` (optional) | string | `seen` of the checks. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Went](#went) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Take an item out of the trash

`POST /api/v1/manage/collections/{collection}/items/{item}/restore`

As a draft. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Do not publish an item later

`DELETE /api/v1/manage/collections/{collection}/items/{item}/schedule`

Ends the plan. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Publish an item later

`PUT /api/v1/manage/collections/{collection}/items/{item}/schedule`

The draft as it is now goes online at that time. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `at` | string | When, like `2030-01-31T09:00:00Z`. |
| `seen` (optional) | string | `seen` of the checks. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Take an item off the site

`POST /api/v1/manage/collections/{collection}/items/{item}/unpublish`

The draft stays. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Went](#went) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### List versions of an item

`GET /api/v1/manage/collections/{collection}/items/{item}/versions`

Newest first. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `limit` | query | Entries in one answer. 1 to 100, otherwise 20. |
| `cursor` | query | `nextCursor` of the answer before. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Version](#version) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Go back to a version of an item

`POST /api/v1/manage/collections/{collection}/items/{item}/versions/{version}/restore`

The draft becomes what it was then. What is online stays. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | Id or slug of the collection. |
| `item` | path | Id or slug of the item. |
| `version` | path | Id of the version. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Item](#item) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### List forms

`GET /api/v1/manage/forms`

With their fields. Needs `forms:read`.

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Form](#form) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### List messages of a form

`GET /api/v1/manage/forms/{form}/messages`

Newest first, in parts of a fixed size. Needs `forms:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `form` | path | Id of the form. |
| `cursor` | query | `nextCursor` of the answer before. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Message](#message) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### List files

`GET /api/v1/manage/media`

Newest first. Needs `media:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `limit` | query | Entries in one answer. 1 to 100, otherwise 20. |
| `cursor` | query | `nextCursor` of the answer before. |
| `q` | query | Words to look for. |
| `kind` | query | Only `image`, `video`, `audio` or `file`. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [File](#file) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Upload a file

`POST /api/v1/manage/media`

A form with one file in `file`. The same file again gives the one that is there. Needs `media:write`.

Send `multipart/form-data` with:

| Key | Type | What it is |
| --- | --- | --- |
| `file` | string | The file. |

| Status | Answer |
| --- | --- |
| 200 | It was there already. `data`: [File](#file) |
| 201 | Made. `data`: [File](#file) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Delete a file

`DELETE /api/v1/manage/media/{file}`

For good. Refused while something shows it. Needs `media:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `file` | path | Id of the file. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Read a file

`GET /api/v1/manage/media/{file}`

What the library knows about it. Needs `media:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `file` | path | Id of the file. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [File](#file) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Change a file

`PATCH /api/v1/manage/media/{file}`

Its description, name or captions. Needs `media:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `file` | path | Id of the file. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `alt` (optional) | string | What an image shows. |
| `captions` (optional) | list of object | Captions of a video, all of them. |
| `name` (optional) | string |  |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [File](#file) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Read the menu

`GET /api/v1/manage/menu`

The links at the top of every page. Needs `site:read`.

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Menu](#menu) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Set the menu

`PUT /api/v1/manage/menu`

All links. Visitors see it at once. Needs `site:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `links` | list of [MenuLink](#menulink) |  |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Menu](#menu) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### This document

`GET /api/v1/manage/openapi.json`

The OpenAPI description of this API. Needs no key.

| Status | Answer |
| --- | --- |
| 200 | The description. object |

### List pages

`GET /api/v1/manage/pages`

Drafts and pages that are online, by address. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `limit` | query | Entries in one answer. 1 to 100, otherwise 20. |
| `cursor` | query | `nextCursor` of the answer before. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [PageLine](#pageline) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Make a page

`POST /api/v1/manage/pages`

A draft with one heading. Nobody sees it before it is published. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `slug` | string | Last part of the address. A page has its whole path here, and the home page has none. |
| `title` | string |  |

| Status | Answer |
| --- | --- |
| 201 | Made. `data`: [Page](#page) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Move a page to the trash

`DELETE /api/v1/manage/pages/{page}`

It can come back. What is online leaves it, which needs `content:publish` too. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Read a page

`GET /api/v1/manage/pages/{page}`

Its draft, with all blocks. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Page](#page) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Change a page

`PATCH /api/v1/manage/pages/{page}`

Its draft. Send one of `title` with `slug`, `seo`, `changes` or `content` at a time. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `changes` (optional) | list of [Change](#change) | Steps, in order. All happen, or none. |
| `content` (optional) | [Block](#block) |  |
| `seo` (optional) | object | Settings to change. Those that are missing stay, `null` empties one. |
| `slug` (optional) | string | Last part of the address. A page has its whole path here, and the home page has none. |
| `title` (optional) | string |  |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Page](#page) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Check a page before publishing

`GET /api/v1/manage/pages/{page}/checks`

The same checks as in the editor. `stop` stops publishing. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Checks](#checks) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Publish a page

`POST /api/v1/manage/pages/{page}/publish`

Puts the draft online. Refused while a check blocks it or an approval is missing. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `seen` (optional) | string | `seen` of the checks. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Went](#went) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Take a page out of the trash

`POST /api/v1/manage/pages/{page}/restore`

As a draft. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Page](#page) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Do not publish a page later

`DELETE /api/v1/manage/pages/{page}/schedule`

Ends the plan. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Publish a page later

`PUT /api/v1/manage/pages/{page}/schedule`

The draft as it is now goes online at that time. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `at` | string | When, like `2030-01-31T09:00:00Z`. |
| `seen` (optional) | string | `seen` of the checks. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Page](#page) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Take a page off the site

`POST /api/v1/manage/pages/{page}/unpublish`

The draft stays. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Went](#went) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### List versions of a page

`GET /api/v1/manage/pages/{page}/versions`

Newest first. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `limit` | query | Entries in one answer. 1 to 100, otherwise 20. |
| `cursor` | query | `nextCursor` of the answer before. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Version](#version) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Go back to a version of a page

`POST /api/v1/manage/pages/{page}/versions/{version}/restore`

The draft becomes what it was then. What is online stays. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `page` | path | Id or slug of the page. Write slashes in it as `%2F`. `index` is the home page. |
| `version` | path | Id of the version. |
| `If-Match` | header | The `ETag` you read. When it was changed since, nothing happens and the answer is 412. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [Page](#page) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 412 | It was changed since the revision in `If-Match`. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### List what another installation could take over

`GET /api/v1/manage/promotion`

Pages, shared parts, page templates of content types and forms, each with a name for its content that is the same in every installation that has the same, and the menu and design as they are online. Needs `content:read`.

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Inventory](#inventory) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Read one thing as it is sent to another installation

`GET /api/v1/manage/promotion/{kind}/{thing}`

What `gesso promote` sends: blocks, settings and the files that stand in it. Needs `content:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `kind` | path | `page`, `part`, `layout` or `form`. |
| `thing` | path | Its id. |
| `live` | query | `true` for what visitors see, and not the draft. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Carried](#carried) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Take over what another installation sent

`POST /api/v1/manage/promotions`

Stores all of it as drafts and in one release, or nothing. Visitors see nothing of it until the release is published. A `menu` needs `content:publish` too, and a `design` needs `site:design`. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `check` (optional) | boolean | Only say whether it would work. |
| `design` (optional) | object | The rest of the look. |
| `files` (optional) | object | What files of the other installation became here, by their ids there. |
| `look` (optional) | object | The look that this was compared with. When it is another one by now, nothing is stored. |
| `menu` (optional) | object | `links` and `languages` of the look. |
| `source` | string | Where it comes from, for people. At most 90 characters. |
| `things` (optional) | list of [Carried](#carried) | At most 99. |

| Status | Answer |
| --- | --- |
| 200 | It would work. Nothing was stored, because `check` was sent. `data`: [Promotion](#promotion) |
| 201 | Made. `data`: [Promotion](#promotion) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Publish a promotion

`POST /api/v1/manage/promotions/{promotion}/publish`

All of it goes online in one step, or nothing. It needs the same approval as in the editor. Needs `content:publish`.

| Parameter | In | What it does |
| --- | --- | --- |
| `promotion` | path | Its id. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `seen` | list of [PromotionSeen](#promotionseen) | `seen` of the answer that made it. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [PromotionOnline](#promotiononline) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Take a promotion back

`POST /api/v1/manage/promotions/{promotion}/undo`

What visitors see and the drafts are as they were before. New pages go to the trash. When something was changed since, nothing is taken back and the answer says what it is. Needs `content:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `promotion` | path | Its id. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 200 | Done. `data`: [PromotionUndone](#promotionundone) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### List old addresses

`GET /api/v1/manage/redirects`

And where they lead. Needs `site:read`.

| Parameter | In | What it does |
| --- | --- | --- |
| `limit` | query | Entries in one answer. 1 to 100, otherwise 20. |
| `cursor` | query | `nextCursor` of the answer before. |

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: list of [Redirect](#redirect) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

### Add an old address

`POST /api/v1/manage/redirects`

It leads to a page or an item, and follows it when that moves. Needs `site:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

Send `application/json` with:

| Key | Type | What it is |
| --- | --- | --- |
| `from` | string | The old address, as a path. |
| `to` | string | Id or path of a page or an item. |

| Status | Answer |
| --- | --- |
| 200 | It was there already. `data`: [Redirect](#redirect) |
| 201 | Made. `data`: [Redirect](#redirect) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Delete an old address

`DELETE /api/v1/manage/redirects/{redirect}`

Visitors get a page that is not there. Needs `site:write`.

| Parameter | In | What it does |
| --- | --- | --- |
| `redirect` | path | Id of the old address. |
| `Idempotency-Key` | header | A name of your own for this request, 1 to 200 signs. Sending the same request with it again within a day gives the first answer and does nothing twice. |

| Status | Answer |
| --- | --- |
| 204 | Done. There is nothing to say. |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 404 | It is not there, or the key is not for it. |
| 409 | It cannot be done as things are, for example because an address is taken or an approval is missing. |
| 413 | The body or the file is too large. |
| 415 | The body is not of the type this address takes. |
| 422 | Something in the body is wrong. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |
| 503 | Nothing can be changed right now: the site is set to read-only (`read_only`). Nothing was changed. |

### Ask how publishing goes

`GET /api/v1/manage/status`

Whether the files of the site are up to date. Needs `site:read`.

| Status | Answer |
| --- | --- |
| 200 | What was asked for. `data`: [Status](#status) |
| 400 | A parameter, a header or the JSON cannot be read. |
| 401 | There is no key, or it does not work. |
| 403 | The key or its person may not do this. |
| 429 | Too many requests, or no space. Wait as long as `Retry-After` says. |

## Objects

### Block

A block of a page.

| Key | Type | What it is |
| --- | --- | --- |
| `binding` (optional) | object or null | The collection that fills it. |
| `children` (optional) | list of [Block](#block) | The blocks in it. |
| `content` (optional) | string or null | A value of its own that few blocks have. |
| `id` (optional) | string | Id of the block. Leave it out for a new one. The outermost block has the id of the page. |
| `kind` | string | What it is, such as `section`, `heading`, `text`, `image` or `button`. |
| `props` (optional) | object | Its settings, such as `text` and `level` of a heading. |
| `style` (optional) | object | Its styles. A key only changes them when its person may change the design. |

### Carried

| Key | Type | What it is |
| --- | --- | --- |
| `of` (optional) | string | Content type of a layout. |
| `over` (optional) | object | What it takes the place of, as it was compared. |
| `thing` | object | The page, part, layout or form, as Gesso writes it. |

### Change

One step of a change of a page. All of a request happen, or none.

| Key | Type | What it is |
| --- | --- | --- |
| `binding` (optional) | object or null | For `set_binding`. |
| `content` (optional) | string or null | For `set_content`. |
| `id` (optional) | string | The block it is about. For all but `insert`. |
| `index` (optional) | integer | For `insert` and `move`: its place there, from 0. |
| `node` (optional) | [Block](#block) |  |
| `op` | string | What to do. One of `insert`, `remove`, `move`, `set`, `unset`, `set_style`, `unset_style`, `set_content`, `set_binding`. |
| `parent` (optional) | string | For `insert` and `move`: the block it goes into. |
| `prop` (optional) | string | For `set`, `unset`, `set_style` and `unset_style`: which one. |
| `value` (optional) | string or number or boolean or object or array or null | For `set` and `set_style`. |

### Checks

| Key | Type | What it is |
| --- | --- | --- |
| `atOnce` | boolean | Whether nothing here needs somebody to look. |
| `findings` | list of [Finding](#finding) |  |
| `live` | string or null | Where it is online now. |
| `seen` | string | Send it back with publish, so that nothing goes online that these checks did not look at. |
| `url` | string or null | Where it would be. |

### Collection

| Key | Type | What it is |
| --- | --- | --- |
| `description` (optional) | string |  |
| `fields` (optional) | list of [Field](#field) |  |
| `id` | string | Id. It never changes. |
| `items` (optional) | integer | How many items it has. |
| `live` (optional) | integer | How many of them are online. |
| `name` | string |  |
| `route` (optional) | string or null | First part of the addresses of its items. `null` when they have no pages. |
| `settings` (optional) | object | `sort`, `feed`, `feedFull`, `seo` and `publicApi`. |
| `singularName` (optional) | string | What one item is called. |
| `slug` | string |  |
| `titleField` (optional) | string or null | Key of the field that names an item. |

### Field

| Key | Type | What it is |
| --- | --- | --- |
| `help` (optional) | string | Shown below it in the editor. |
| `id` | string | Id. It never changes. |
| `key` | string | Its name in `data`. |
| `name` | string | Its name for people. |
| `options` (optional) | [FieldOptions](#fieldoptions) |  |
| `position` (optional) | integer |  |
| `required` (optional) | boolean |  |
| `type` | string | What it holds. One of `text`, `longtext`, `richtext`, `number`, `date`, `datetime`, `bool`, `select`, `image`, `gallery`, `file`, `url`, `email`, `color`, `ref`, `multiref`, `repeater`, `json`. |

### FieldOptions

| Key | Type | What it is |
| --- | --- | --- |
| `collection` (optional) | string | Slug of the collection that a reference points into. |
| `default` (optional) | string or number or boolean or object or array or null | Value of a new item. `$now` in a date is the day it is made. |
| `fields` (optional) | list of object | Fields of every row of a repeater. |
| `localizable` (optional) | boolean |  |
| `max` (optional) | number |  |
| `min` (optional) | number | Characters of a text, value of a number, count of anything repeated. |
| `multiple` (optional) | boolean | A select takes several choices. |
| `options` (optional) | list of object | Choices of a select. |
| `options[].label` | string | |
| `options[].value` | string | |
| `pattern` (optional) | string | Regular expression for the whole text. |
| `placeholder` (optional) | string |  |
| `unique` (optional) | boolean | No two items may have the same value. |

### File

A file of the media library.

| Key | Type | What it is |
| --- | --- | --- |
| `alt` (optional) | string | What an image shows, for people who do not see it. |
| `bytes` (optional) | integer | Its size. |
| `captions` (optional) | list of object | Captions of a video. |
| `createdAt` (optional) | integer | When it was uploaded. In milliseconds since 1970. |
| `durationMs` (optional) | integer or null |  |
| `height` (optional) | integer or null |  |
| `id` | string | Id. It never changes. |
| `kind` (optional) | string | One of `image`, `video`, `audio`, `file`. |
| `mime` (optional) | string |  |
| `name` (optional) | string | Its file name. |
| `src` | string | Its address on the site. |
| `url` | string | Its whole address. |
| `variants` (optional) | list of object | Smaller sizes of an image. |
| `width` (optional) | integer or null |  |

### Finding

| Key | Type | What it is |
| --- | --- | --- |
| `code` | string |  |
| `fields` (optional) | list of string | Fields it is about. |
| `known` | boolean | It is in the version that is online too. |
| `level` | string | `stop` stops publishing, `warn` is something visitors would notice, `note` is good to know. One of `stop`, `warn`, `note`. |
| `links` (optional) | list of string | Addresses it is about. |
| `message` | string |  |
| `nodes` (optional) | list of string | Ids of the blocks it is about. |
| `title` | string |  |

### Form

| Key | Type | What it is |
| --- | --- | --- |
| `active` | boolean | Whether it takes messages. |
| `fields` | list of object | Its fields, in order. |
| `id` | string | Id. It never changes. |
| `title` | string |  |

### Inventory

| Key | Type | What it is |
| --- | --- | --- |
| `collections` | list of string | Slugs of the content types. |
| `files` | object | What files of other installations became here. |
| `format` | integer |  |
| `look` | object |  |
| `site` | string |  |
| `things` | list of [InventoryLine](#inventoryline) |  |
| `version` | string | Version of Gesso. |

### InventoryLine

| Key | Type | What it is |
| --- | --- | --- |
| `draft` | string | Name for the content of the draft. |
| `id` | string |  |
| `kind` | string | One of `page`, `part`, `layout`, `form`. |
| `live` (optional) | string | The same for what visitors see. Missing when they see nothing. |
| `of` (optional) | string | Content type of a layout. |
| `release` (optional) | string | The release that has it already. |
| `revision` | integer |  |
| `slug` (optional) | string | Address of a page. |
| `title` | string |  |

### Item

| Key | Type | What it is |
| --- | --- | --- |
| `createdAt` | integer | When it was made. In milliseconds since 1970. |
| `data` | object | Its values by the keys of the fields. An empty field is not there. |
| `id` | string | Id. It never changes. |
| `position` | integer | Its place in the order that people set by hand: a lower number comes first. Numbers can be left out or below zero. |
| `problems` (optional) | list of [ValueProblem](#valueproblem) | What has to be put right before it can go online. Not in lists. |
| `publishedAt` | integer or null | When the version that is online was published. In milliseconds since 1970. |
| `review` | string or null | `requested`, `approved` or `changes_requested` while a review is open. |
| `revision` | integer | Goes up with every change of the draft. The same number is in the `ETag`. |
| `scheduledFor` | string or null | When it goes online by itself. |
| `seo` | [ItemSeo](#itemseo) |  |
| `slug` | string | Last part of its address. |
| `state` | string | Where it stands. One of `draft`, `published`, `changed`, `trashed`. |
| `title` | string |  |
| `updatedAt` | integer | Last change. In milliseconds since 1970. |

### ItemSeo

Search settings of an item. What is missing comes from its fields.

| Key | Type | What it is |
| --- | --- | --- |
| `canonical` (optional) | string | Another address that search engines should prefer. |
| `description` (optional) | string | Text in search results. |
| `noindex` (optional) | boolean | Keeps it out of search engines. |
| `socialDescription` (optional) | string |  |
| `socialImage` (optional) | string | Id or address of an image for social networks. |
| `socialTitle` (optional) | string |  |
| `title` (optional) | string | Title in search results. |

### Me

| Key | Type | What it is |
| --- | --- | --- |
| `collections` | array or null | Slugs of the only collections it is for, or `null`. |
| `key` | string | What the key is called. |
| `person` | string | Whose key it is. |
| `scopes` | list of string | What the key may do now. Less than it was given when its person may do less now. |
| `site` | [Site](#site) |  |
| `version` | string | Version of Gesso. |

### Menu

| Key | Type | What it is |
| --- | --- | --- |
| `links` | list of [MenuLink](#menulink) |  |
| `revision` | integer | Goes up with every change. The same number is in the `ETag`. |

### MenuLink

| Key | Type | What it is |
| --- | --- | --- |
| `depth` (optional) | integer | 1 for a link below the one before it. |
| `href` | string | Address or path. |
| `label` | string |  |

### Message

| Key | Type | What it is |
| --- | --- | --- |
| `answers` | list of string | One answer for every field of the form, in the same order. |
| `createdAt` | string or integer | When it was sent. |
| `id` | string | Id. It never changes. |

### Page

| Key | Type | What it is |
| --- | --- | --- |
| `content` | [Block](#block) |  |
| `id` | string | Id. It never changes. |
| `publishedAt` | integer or null | When the version that is online was published. In milliseconds since 1970. |
| `review` | string or null | `requested`, `approved` or `changes_requested` while a review is open. |
| `revision` | integer | Goes up with every change of the draft. The same number is in the `ETag`. |
| `scheduledFor` | string or null | When it goes online by itself. |
| `seo` | [Seo](#seo) |  |
| `slug` | string | Last part of the address. A page has its whole path here, and the home page has none. |
| `state` | string | `draft` was never online or was taken off, `published` is online as it is, `changed` is online with newer changes in the draft. One of `draft`, `published`, `changed`. |
| `title` | string |  |
| `updatedAt` | integer | Last change. In milliseconds since 1970. |

### PageInfo

| Key | Type | What it is |
| --- | --- | --- |
| `limit` | integer |  |
| `nextCursor` | string or null | Send it as `cursor` for the next part. `null` at the end. |
| `total` (optional) | integer | How many match in all. |

### PageLine

| Key | Type | What it is |
| --- | --- | --- |
| `id` | string | Id. It never changes. |
| `review` | string or null | `requested`, `approved` or `changes_requested` while a review is open. |
| `revision` | integer | Goes up with every change of the draft. The same number is in the `ETag`. |
| `scheduledFor` | string or null | When it goes online by itself. |
| `slug` | string | Last part of the address. A page has its whole path here, and the home page has none. |
| `state` | string | `draft` was never online or was taken off, `published` is online as it is, `changed` is online with newer changes in the draft. One of `draft`, `published`, `changed`. |
| `title` | string |  |
| `updatedAt` | integer | Last change. In milliseconds since 1970. |

### Problem

What every refused request answers, after RFC 9457. More keys can be there.

| Key | Type | What it is |
| --- | --- | --- |
| `code` | string | Stays the same, for programs. For example `scope`, `changed` or `validation`. |
| `detail` | string | What is wrong, for people. |
| `field` (optional) | string | The key of the body it is about. |
| `parameter` (optional) | string | The parameter it is about. |
| `revision` (optional) | integer or null | The revision that is there now. |
| `scope` (optional) | string | The scope that is missing. |
| `status` | integer |  |
| `title` | string | Words of the status. |
| `type` | string | `about:blank`. The code says what it is. |

### Promotion

| Key | Type | What it is |
| --- | --- | --- |
| `changed` | list of object |  |
| `changed[].id` | string | |
| `changed[].kind` | string | |
| `changed[].made` | boolean | |
| `changed[].title` | string | |
| `id` | string or null | `null` after a check. |
| `release` | object or null | `null` after a check. |
| `seen` | list of [PromotionSeen](#promotionseen) |  |
| `waitForApproval` | integer |  |

### PromotionOnline

| Key | Type | What it is |
| --- | --- | --- |
| `release` | [PromotionRelease](#promotionrelease) |  |
| `site` | string or null |  |
| `siteError` | string or null |  |

### PromotionRelease

| Key | Type | What it is |
| --- | --- | --- |
| `id` | string |  |
| `name` | string |  |
| `review` | string | One of `none`, `in_review`, `changes_requested`, `approved`. |
| `state` | string | One of `open`, `planned`, `published`, `put_back`. |

### PromotionSeen

| Key | Type | What it is |
| --- | --- | --- |
| `id` | string |  |
| `seen` | string |  |

### PromotionUndone

| Key | Type | What it is |
| --- | --- | --- |
| `stay` | list of string | Forms that stay, because somebody may have answered them. |

### Redirect

| Key | Type | What it is |
| --- | --- | --- |
| `createdAt` | string or integer | When it was made. |
| `from` | string | The old address, as a path. |
| `id` | string | Id. It never changes. |
| `target` | object or null | The page or item, as `type` and `id`. |
| `to` | string or null | Where it leads. `null` while that is not online. |

### Seo

Search settings of a page.

| Key | Type | What it is |
| --- | --- | --- |
| `canonical` | string | Another address that search engines should prefer. |
| `description` | string | Text in search results. |
| `noindex` | boolean | Keeps it out of search engines. |
| `redirects` | list of string | Old addresses that lead here. |
| `socialDescription` | string |  |
| `socialImage` | string | Id or address of an image for social networks. |
| `socialTitle` | string |  |
| `title` | string | Title in search results. |

### Site

| Key | Type | What it is |
| --- | --- | --- |
| `id` | string | Id. It never changes. |
| `name` | string |  |
| `url` | string or null | Where visitors find it. `null` until an address is set. |

### Status

Whether the files of the site are up to date.

| Key | Type | What it is |
| --- | --- | --- |
| `lastBackupAt` | integer or null | When the last backup was made here, in milliseconds since 1970. `null` when there is none. |
| `lastPublishedAt` | integer or null | When a page or an entry went online last, in milliseconds since 1970. |
| `state` | string | How the files of the site are: `ok`, `building`, `failed` or `no_site`. |
| `version` | string | Version of Gesso. |
| `waitingReviews` | integer | How many drafts and releases wait for a review. |

### ValueProblem

| Key | Type | What it is |
| --- | --- | --- |
| `code` (optional) | string |  |
| `field` | string | Key of the field. |
| `message` | string |  |

### Version

| Key | Type | What it is |
| --- | --- | --- |
| `author` | string or null | Who made it. |
| `createdAt` | string or integer | When. |
| `id` | string | Id. It never changes. |
| `kind` | string | Why it was kept, such as `published`. |
| `name` | string | What somebody called it, or nothing. |

### Went

| Key | Type | What it is |
| --- | --- | --- |
| `id` | string | Id. It never changes. |
| `publishedAt` | integer or null | When the version that is online was published. In milliseconds since 1970. |
| `review` | string or null | `requested`, `approved` or `changes_requested` while a review is open. |
| `revision` | integer | Goes up with every change of the draft. The same number is in the `ETag`. |
| `scheduledFor` | string or null | When it goes online by itself. |
| `site` | string or null | How the files of the site are: `ok`, `building`, `failed` or `no_site`. |
| `siteError` | string or null | What went wrong while they were built. |
| `slug` | string | Last part of the address. A page has its whole path here, and the home page has none. |
| `state` | string | `draft` was never online or was taken off, `published` is online as it is, `changed` is online with newer changes in the draft. One of `draft`, `published`, `changed`. |
| `title` | string |  |
| `url` | string or null | Where it is online. |
