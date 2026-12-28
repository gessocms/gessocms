+++
title = "Tools for AI apps"
description = "Gesso speaks the Model Context Protocol. What an app can call, how it signs in, and how to connect a script."
weight = 68
[extra]
group = "Most asked for"
+++

1. **Make a key**
   For an app that signs in by itself, you need none: see [Work with Claude or ChatGPT](@/write/claude.md). For a script, open **AI apps** and make a key with the rights it needs.
2. **Ask which tools there are**

<div class="ask">

```sh,name=Ask
export GESSO_AI_KEY=gso_…
curl -sS -H "Authorization: Bearer $GESSO_AI_KEY" -H 'Content-Type: application/json' \
  -d '{ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }' \
  https://www.example.com/mcp
```

</div>

3. **Call one**

<div class="ask">

```sh,name=Ask
curl -sS -H "Authorization: Bearer $GESSO_AI_KEY" -H 'Content-Type: application/json' \
  -d '{ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "find_content", "arguments": { "text": "opening hours" } } }' \
  https://www.example.com/mcp
```

</div>

```json,name=Answer
{
  "jsonrpc": "2.0",
  "id": 2,
  "result": {
    "content": [
      { "type": "text", "text": "posts/opening-hours#title  \"Opening hours\"  Live" }
    ],
    "isError": false
  }
}
```

The real text goes on: it also says what was not searched. The place at the beginning of a line is what `read_content` and `edit_content` take.

## The tools

| Tool | What it does | Level |
| --- | --- | --- |
| `get_site` | Name, menu, pages, collections, blocks and design | Look |
| `find_content` | Finds text, links to a page, and pictures or pages without a description | Look |
| `read_content` | One page, item or picture | Look |
| `read_change` | What a change suggests, and what people answered | Look |
| `create_content` | A new page or item, as a draft | Suggest changes |
| `edit_content` | Changes texts, blocks, fields and descriptions | Suggest changes |
| `edit_site` | Another menu, other design values, redirects | Suggest changes |
| `add_media` | A picture or document that comes with a change | Suggest changes |
| `undo_change` | Takes its own change back while nobody has decided | Suggest changes |
| `publish_change` | Publishes what a person has kept, now or later, of pages and entries that are online already. The first time, a person publishes them | Suggest, and publish what people kept |

On a site with [several languages](@/write/translate.md#what-the-list-says), `find_content` with `missing: translation` lists what is not translated or not current. `create_content` with `translation_of` and `language` suggests the copy, and `edit_content` its texts. Each is a suggestion as everything else here, and a person keeps and publishes it. The menu and the forms of another language are translated by people, in the editor.

## A desktop app on the same computer

Claude on the web and ChatGPT run on other computers and cannot reach `localhost`. Use an app on the same computer, such as Claude Code. Do not open a port on your router for this.

A desktop app that starts a program instead of opening an address can use `gesso mcp`, which passes its messages on to the Gesso that is running. It needs a key:

```json
{
  "mcpServers": {
    "gesso": {
      "command": "gesso",
      "args": ["mcp", "--url", "http://127.0.0.1:4848/mcp"],
      "env": { "GESSO_MCP_KEY": "gso_..." }
    }
  }
}
```

## Keys

Some apps and scripts cannot sign in through a browser. Make a key under **AI apps** and let them send it as `Authorization: Bearer gso_...`. A key has a level and ends after 30 days, 90 days, a year, or never. It is shown once. Treat it like a password. You get a notification for a new key as for a new app, so that you hear of one that somebody else made with your account.

## If it went wrong

- **401.** The key is over or was deleted, or the address is not the one of the editor.
- **A tool is not in the list.** The key does not have the right for it.
- **429, or the app says that it has to wait.** It reached its [limit](#limits).

## Limits

Each connection may make 60 calls in a minute and 1,000 in a day, with up to 100 edits in one call and requests of up to 256 KB. Owners change this under **AI apps**. An app that reaches a limit is told how long to wait.

One person can have 50 connections that work, apps and keys together. The page that asks you says when the list is full.

## The protocol

`POST /mcp` answers in plain JSON, without a stream and without sessions. It speaks the revisions `2026-07-28` (with `server/discover`) and `2025-11-25`, `2025-06-18` and `2025-03-26` (with `initialize`). Methods: `ping`, `tools/list`, `tools/call`. An answer has at most 40,000 characters. A call that cannot be done answers with `isError` and a text that begins with a code such as `ref_not_found` or `changed_since` and says what to do next; nothing was changed then. `GET /mcp` with `Accept: text/event-stream` answers 405, because there is no stream to open.

Several messages in one request are for the revision `2025-03-26` only, the one that had them: up to 50, without `initialize`, and each call counts against the limits. A request without the `MCP-Protocol-Version` header is read as that revision. The later ones answer 400.

`gesso mcp` waits once, for up to 10 seconds, when the site answers that there were too many requests. If the site cannot be reached or refuses, every message with an `id` gets an error, also when several came in one line.

Sign-in is OAuth 2.1 with PKCE (S256). An app identifies itself with the https address of a [client metadata document](https://datatracker.ietf.org/doc/draft-ietf-oauth-client-id-metadata-document/); there is no registration endpoint and no client secret.

| Path | Purpose |
| --- | --- |
| `/.well-known/oauth-protected-resource/mcp` | Which server issues tokens |
| `/.well-known/oauth-authorization-server` | Its endpoints |
| `/oauth/authorize` | Sends the person to the editor |
| `/oauth/token` | Codes and refresh tokens |
| `/oauth/revoke` | Ends a connection |
| `/mcp/files/...` | Takes one file with `PUT`, at an address from `add_media` that works once and for one hour |
