+++
title = "API reference"
description = "Every path, parameter and answer of the public REST API, made from its OpenAPI 3.1 document."
weight = 80
[extra]
group = "Programs"
+++

Published pages and items only, never a draft. No sign-in, no cookies, and any website may call it. Every path also answers `HEAD` and `OPTIONS`. Collections that are switched off for the API do not appear at all. The same content is at `/graphql`.

This page is made from the OpenAPI 3.1 document that every Gesso serves at `/api/v1/openapi.json`. Most tools for APIs can read it, for example to make a client in your language. How to sort, filter and page is explained with examples in [Read content through the API](@/build/content-api.md).

## Paths

### List the collections

`GET /api/v1/collections`

The public collections and their fields, with what each field can be asked for.

| Status | Answer |
| --- | --- |
| 200 | The collections. [CollectionList](#collectionlist) |
| 304 | Nothing has changed since the answer with this `ETag`. |
| 400 | A parameter is unknown, twice there or not valid. `message` says which. [Error](#error) |
| 404 | There is no such published page, collection or item, or no site at this host name. [Error](#error) |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

### List the items of a collection

`GET /api/v1/collections/{collection}/items`

Published items. Without `sort` they come in the order of their address.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | The `slug` of the collection. |
| `limit` | query | How many to answer with at once. 1 to 100, otherwise 20. |
| `cursor` | query | `page.nextCursor` of the part before, to go on from there. Send the same `sort`, `filter` and `language` with it. |
| `language` | query | Only what is in this language, on a site with several, such as `pt-BR`. Without it, all languages are in the list. |
| `sort` | query | `slug`, `updatedAt`, `publishedAt`, `position` or the key of a field whose `sort` is true. A `-` in front turns it round. A field with one of those four names is reached as `data.slug`. |
| `filter` | query | `filter[field]=value` keeps the items that have this value. `filter[field][op]=value` compares in another way: `eq`, `ne`, `contains`, `lt`, `lte`, `gt`, `gte`, `empty` or `not_empty`. Which of them a field knows is in its `filters`. `updatedAt` and `publishedAt` know `lt`, `lte`, `gt` and `gte`. `filter[author.name]=value` asks for a field of the item that `author` refers to, if its collection is public. At most 3 filters of a request can do that. All filters have to fit. At most 8 filters, together with those in `anyOf`. |
| `anyOf` | query | Groups of filters, of which one has to fit. `anyOf[1][title]=Hello&anyOf[2][price][lt]=10` finds the items with this title and those that cost less than 10. Filters with the same number belong together, and all of them have to fit. The names and operators are those of `filter`. |
| `expand` | query | Keys of up to 10 fields, with commas between them. The items and files they point at stand in the place of their ids. `author.photo` also puts the photo into the author. |

| Status | Answer |
| --- | --- |
| 200 | One part of the list. [ItemList](#itemlist) |
| 304 | Nothing has changed since the answer with this `ETag`. |
| 400 | A parameter is unknown, twice there or not valid. `message` says which. [Error](#error) |
| 404 | There is no such published page, collection or item, or no site at this host name. [Error](#error) |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

### Read an item

`GET /api/v1/collections/{collection}/items/{item}`

One published item.

| Parameter | In | What it does |
| --- | --- | --- |
| `collection` | path | The `slug` of the collection. |
| `item` | path | Address of the item, its `slug`. |
| `expand` | query | Keys of up to 10 fields, with commas between them. The items and files they point at stand in the place of their ids. `author.photo` also puts the photo into the author. |

| Status | Answer |
| --- | --- |
| 200 | The item. [ItemAnswer](#itemanswer) |
| 304 | Nothing has changed since the answer with this `ETag`. |
| 400 | A parameter is unknown, twice there or not valid. `message` says which. [Error](#error) |
| 404 | There is no such published page, collection or item, or no site at this host name. [Error](#error) |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

### This document

`GET /api/v1/openapi.json`

The OpenAPI description of the API.

| Status | Answer |
| --- | --- |
| 200 | The description. [Description](#description) |
| 304 | Nothing has changed since the answer with this `ETag`. |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

### List the pages

`GET /api/v1/pages`

Every published page in the order of its address, without its content.

| Parameter | In | What it does |
| --- | --- | --- |
| `limit` | query | How many to answer with at once. 1 to 100, otherwise 20. |
| `cursor` | query | `page.nextCursor` of the part before, to go on from there. Send the same `sort`, `filter` and `language` with it. |
| `language` | query | Only what is in this language, on a site with several, such as `pt-BR`. Without it, all languages are in the list. |

| Status | Answer |
| --- | --- |
| 200 | One part of the list. [PageList](#pagelist) |
| 304 | Nothing has changed since the answer with this `ETag`. |
| 400 | A parameter is unknown, twice there or not valid. `message` says which. [Error](#error) |
| 404 | There is no such published page, collection or item, or no site at this host name. [Error](#error) |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

### Read a page

`GET /api/v1/pages/{path}`

One published page with its content as a tree of blocks.

| Parameter | In | What it does |
| --- | --- | --- |
| `path` | path | Address of the page, such as `about` or `docs/setup`. `index` is the home page. A slash inside it can be sent as it is or as `%2F`. |

| Status | Answer |
| --- | --- |
| 200 | The page. [PageAnswer](#pageanswer) |
| 301 | The page has another address now. |
| 304 | Nothing has changed since the answer with this `ETag`. |
| 400 | A parameter is unknown, twice there or not valid. `message` says which. [Error](#error) |
| 404 | There is no such published page, collection or item, or no site at this host name. [Error](#error) |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

### Read a draft

`GET /api/v1/preview`

The page or item that a preview link shows, as it would be answered if its draft were published now. For the server of your own front end. See [Show drafts](https://docs.gessocms.com/build/preview/).

| Parameter | In | What it does |
| --- | --- | --- |
| `X-Gesso-Preview` | header | The `token` that the link brought to your front end. |
| `path` | query | The `path` that came with it. A link to the whole site needs it to know which draft is meant. Without it, that is the home page. |
| `expand` | query | Keys of up to 10 fields, with commas between them. The items and files they point at stand in the place of their ids. `author.photo` also puts the photo into the author. |

| Status | Answer |
| --- | --- |
| 200 | The draft. Never keep this answer for somebody else. [PreviewAnswer](#previewanswer) |
| 400 | A parameter is unknown, twice there or not valid. `message` says which. [Error](#error) |
| 403 | The link has ended, was withdrawn, never was there, or has a password. [Error](#error) |
| 404 | There is no such published page, collection or item, or no site at this host name. [Error](#error) |
| 429 | Too many requests from this address. [Error](#error) |
| 503 | Too many requests at the same time. [Error](#error) |

## Objects

### Block

A block of a page. Besides these keys it has its settings, texts and styles.

| Key | Type | What it is |
| --- | --- | --- |
| `children` (optional) | list of [Block](#block) |  |
| `id` | string |  |
| `kind` | string | What it is, such as `section`, `heading` or `image`. |

### Collection

| Key | Type | What it is |
| --- | --- | --- |
| `fields` | list of [Field](#field) |  |
| `name` | string |  |
| `slug` | string |  |

### CollectionList

| Key | Type | What it is |
| --- | --- | --- |
| `data` | list of [Collection](#collection) |  |

### Description

An OpenAPI 3.1 document.

| Key | Type | What it is |
| --- | --- | --- |
| `info` | object |  |
| `openapi` | string |  |
| `paths` | object |  |

### Error

| Key | Type | What it is |
| --- | --- | --- |
| `error` | string | A word for programs, such as `not_found`. |
| `message` | string | A sentence for people. |

### Field

| Key | Type | What it is |
| --- | --- | --- |
| `collection` (optional) | string | For a reference, the collection it leads to if that is public. |
| `expand` | boolean | Whether `expand` takes it. |
| `filters` | list of string | What `filter[key][op]` can ask for. |
| `key` | string | Name of the field in `data` of an item. |
| `multiple` (optional) | boolean | Whether a select field takes several choices. |
| `name` | string |  |
| `options` (optional) | list of [Option](#option) | The choices of a select field. |
| `required` | boolean |  |
| `sort` | boolean | Whether `sort` takes it. |
| `type` | string | One of `text`, `longtext`, `richtext`, `number`, `date`, `datetime`, `bool`, `select`, `image`, `gallery`, `file`, `url`, `email`, `color`, `ref`, `multiref`, `repeater`, `json`. |

### File

What `expand` puts in the place of a file.

| Key | Type | What it is |
| --- | --- | --- |
| `bytes` | integer |  |
| `id` | string |  |
| `name` | string |  |
| `type` | string |  |
| `url` | string |  |

### Image

What `expand` puts in the place of a picture.

| Key | Type | What it is |
| --- | --- | --- |
| `alt` | string |  |
| `height` | integer |  |
| `id` | string |  |
| `sizes` | list of object | Smaller copies. |
| `sizes[].height` | integer | |
| `sizes[].url` | string | |
| `sizes[].width` | integer | |
| `type` | string | Media type, such as `image/jpeg`. |
| `url` | string |  |
| `width` | integer |  |

### Item

| Key | Type | What it is |
| --- | --- | --- |
| `data` | object | Its values by the key of the field. A field without a value is left out. References and files are ids, or an `Item`, an `Image` or a `File` where `expand` named them, and `null` when that is not public. |
| `id` | string |  |
| `language` (optional) | string | The language it is in. Only there on a site with several. |
| `publishedAt` | integer | When it first went live, or the date it was given, in milliseconds since 1970. |
| `slug` | string |  |
| `translations` (optional) | list of [Translation](#translation) | The same in the other languages, as far as it is published. Only there on a site with several, and not on what `expand` put in. |
| `updatedAt` | integer | When this version went live, in milliseconds since 1970. |
| `url` | string or null | `null` for items without a page of their own. |

### ItemAnswer

| Key | Type | What it is |
| --- | --- | --- |
| `data` | [Item](#item) |  |

### ItemList

| Key | Type | What it is |
| --- | --- | --- |
| `data` | list of [Item](#item) |  |
| `page` | [Part](#part) |  |

### Option

| Key | Type | What it is |
| --- | --- | --- |
| `label` | string |  |
| `value` | string |  |

### Page

| Key | Type | What it is |
| --- | --- | --- |
| `language` (optional) | string | The language it is in. Only there on a site with several. |
| `publishedAt` | integer | When this version went live, in milliseconds since 1970. |
| `seo` | object | Search and social settings of the page. |
| `slug` | string | Address without the outer slashes. Empty for the home page. |
| `title` | string |  |
| `translations` (optional) | list of [Translation](#translation) | The same in the other languages, as far as it is published. Only there on a site with several. |
| `tree` | [Block](#block) |  |
| `url` | string | Whole address, or the path while the site has none. |

### PageAnswer

| Key | Type | What it is |
| --- | --- | --- |
| `data` | [Page](#page) |  |

### PageList

| Key | Type | What it is |
| --- | --- | --- |
| `data` | list of [PageSummary](#pagesummary) |  |
| `page` | [Part](#part) |  |

### PageSummary

A page without its content.

| Key | Type | What it is |
| --- | --- | --- |
| `language` (optional) | string | The language it is in. Only there on a site with several. |
| `publishedAt` | integer | When this version went live, in milliseconds since 1970. |
| `slug` | string | Address without the outer slashes. Empty for the home page. |
| `title` | string |  |
| `translations` (optional) | list of [Translation](#translation) | The same in the other languages, as far as it is published. Only there on a site with several. |
| `url` | string | Whole address, or the path while the site has none. |

### Part

Where a part stands in its list.

| Key | Type | What it is |
| --- | --- | --- |
| `limit` | integer | The most entries of this part. |
| `nextCursor` | string or null | Send it as `cursor` for the next part. `null` at the end. |
| `total` | integer | How many there are in all parts. |

### Preview

| Key | Type | What it is |
| --- | --- | --- |
| `collection` (optional) | string | The `slug` of the collection of the item. |
| `expiresAt` | integer | When the link ends, in milliseconds since 1970. |
| `item` (optional) | [Item](#item) |  |
| `page` (optional) | [Page](#page) |  |
| `path` | string or null | Where the draft would be on the site, or `null` when its collection has no pages. |
| `type` | string | Whether `page` or `item` is there. One of `page`, `item`. |

### PreviewAnswer

| Key | Type | What it is |
| --- | --- | --- |
| `data` | [Preview](#preview) |  |

### Translation

Where the same is in another language.

| Key | Type | What it is |
| --- | --- | --- |
| `language` | string |  |
| `slug` | string |  |
| `url` | string or null | `null` for items without a page of their own. |
