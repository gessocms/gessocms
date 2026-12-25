+++
title = "AI apps"
description = "Connect Claude, ChatGPT or another app to your site, decide what it may do, and take it away again."
+++

An AI app that speaks the Model Context Protocol (MCP) can work with your site. You connect it once in your browser, and it then acts for you: never with more rights than you have.

This is not the [AI tab](@/ai.md). The AI tab sends your prompt to a provider with your own API key. Here the app comes to Gesso, with the subscription you already have, and Gesso sends nothing to anybody by itself.

## What an app can do

It works with your site through ten tools:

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
| `publish_change` | Publishes what a person has kept, now or later | Suggest, and publish what people kept |

An app never gets messages from visitors, passwords, or the accounts of your team. It reads the name of a colleague only where that person answered one of its suggestions or changed the same place. It cannot delete anything for good, import, change settings or change the fields of a collection, and it does not see private comments of others.

You choose the level when you connect the app:

| Level | What it allows |
| --- | --- |
| Look | Read the site, drafts too. |
| Suggest changes | Suggest changes that a person keeps or discards. Chosen for you. |
| Suggest, and publish what people kept | Also publish what a person has kept. Offered only to people who may publish. |

On a site with [several languages](@/publish.md#more-than-one-language), `find_content` with `missing: translation` lists what is not translated or not current. `create_content` with `translation_of` and `language` suggests the copy, and `edit_content` its texts. Each is a suggestion as everything else here, and a person keeps and publishes it. The menu and the forms of another language are translated by people, in the editor.

### Changes

Everything an app suggests belongs to a change with one sentence about its purpose. Nothing that visitors see is different until a person keeps it.

- **Pages and items** get suggestions. When you keep them they are in the draft, and you publish it as always. If you wrote in the same place in the meantime, you are asked which text stays.
- **New pages and items** are real drafts, marked as made by the app and not read yet.
- **Menu, design and redirects** have no draft, so visitors see them as soon as somebody keeps them. That person needs the right to change the menu, the design or to publish. If your site asks for an approval, keeping a menu or a design sends a request for one, and a redirect needs an owner who gives a reason.
- **A page that goes to the trash** can leave its address to a redirect in the same change. Both happen when you keep them together. Taking them back restores the page as a draft and ends the redirect.
- **Pictures** can come from the app itself or from an address on another site. Gesso does not ask that address when the change is suggested or read, only when somebody keeps it or asks to see the picture. Files of a change that nobody kept leave the library again.

A change that nobody has decided about ends after 30 days. Drafts it made go to the trash then, unless somebody has written in them. A connection can have 20 changes open. Every change is in the activity list with the person and the app.

An app cannot publish a change before a person has kept it, and not when the same draft holds an edit by somebody else. It never goes past an approval that your site asks for.

## Look at a suggestion

What an app suggests waits on **Home** and in the bell of everybody who can edit, such as "Claude suggests 2 changes". Nothing has changed on your site until somebody keeps it. **Review** opens one screen with

- the note of the app, its name, and who asked it;
- every new address outside your site in full: links, embeds, pictures and redirects. That is how a page takes words of its readers elsewhere, so read these first;
- each page with the words before and after, and every change of a style, also of those for dark mode and for a state such as pointed at. **Show it on the page** draws both next to each other, for a desktop or a phone, and in dark colors when your site has them. Tabs and folded parts that hold a change are open there. A price or another value says what it belongs to, such as "Shoulder of lamb · Price".

**Keep** puts the change of a page into its draft, **Discard** drops it, and **Keep all** and **Discard all** do so for every page. Each single change of a page has a **Discard** of its own, so you can keep the rest. What belongs together, such as the cells of one new row, goes together. What was decided stays on the screen, with the words before and after.

With the right to publish you also get **Keep and publish**. Before you press it, each page says whether it goes online or why it stays a draft: Gesso runs the same checks that publishing does. When only some of them can, the button says how many, such as "Keep all, 2 of 3 go online". A site that asks for approval still asks. The menu, the design and redirects are online as soon as you keep them, and the screen says so there. The button names what goes online at once, such as "Keep all, the menu goes online". What you changed yourself in the same draft goes online with **Keep and publish**, and the review says so before. A draft that holds changes of a colleague stays a draft.

**Take it back** ends what you kept, for one page or for all of them, also in the menu, the design and the redirects, as long as nobody changed the same place since. What others wrote elsewhere on the page stays. Where the page is online already, visitors read the text until you publish the page again: **Take it back and publish** does both. A new page and loaded files stay, for you to delete. After **Discard** or **Take it back**, **Bring it back** shows the suggestion again, unless files came with it.

You find a decided suggestion again under **Settings → Activity**, in the audit log, and in the **History** of a page at the version **Before a suggestion was kept**. Each has a link to it for 180 days.

A page that is in the trash cannot take a suggestion. Restore it first, or discard what waits for it.

When somebody changed the same text after the app had read it, that place shows both texts. **Keep all** leaves the text of your colleague alone. You can use the text of the app there, one page at a time.

**Reply** leaves a note that the app reads the next time it asks. The end of the screen says when the suggestion expires.

Opening a suggestion asks no other computer for anything. A picture from another site is shown as a box with its address, because an address can carry words of a private draft with it. **Load picture** gets it through your server. The same holds for the editor and the preview of a draft that an app wrote and nobody has read.

## Connect one

Owners open **Settings → AI → AI apps**, everybody else the link **AI apps** under **Account**. Everybody with an account on the site can connect apps for themselves.

1. Copy the address. It is the address of your editor with `/mcp` at the end. Gesso checks whether the address answers and says what is wrong if it does not.
2. Paste it in the app. [Claude](https://claude.com/docs/connectors/custom/add-unlisted.md) calls it a custom connector, [ChatGPT](https://developers.openai.com/api/docs/guides/developer-mode.md) has it in developer mode. For [Claude Code](https://code.claude.com/docs/en/mcp.md):

   ```bash
   claude mcp add --transport http gesso 'https://cms.example.com/mcp'
   ```

3. The app opens a page of your editor. It shows who is asking and where you go afterwards. Sign in if you are asked to, choose a level and press **Connect**.

The name on that page is what the app calls itself. The address under it is where its description came from, and that part is checked. Any program on your computer can use any name, so the page warns you when the app runs there.

If you have connected the same app before, the page offers to replace that connection. For an app on the web this is preselected. For one on a computer it is not, because the app on your other computer would lose access.

When an app asks in a way Gesso cannot answer, the page says so and stays open. It shows where the app wants you to go, and you decide whether to go there.

### A site on your own computer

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

### Keys

Some apps and scripts cannot sign in through a browser. Make a key under **AI apps** and let them send it as `Authorization: Bearer gso_...`. A key has a level and ends after 30 days, 90 days, a year, or never. It is shown once. Treat it like a password. You get a notification for a new key as for a new app, so that you hear of one that somebody else made with your account.

## Disconnect

**AI apps** lists your connections with where the app signed in and was described, when it was connected, its level and the day of the last call. **Disconnect** works at once. People who may manage the team see and end the connections of everybody.

Apps and keys have access of their own, so they do not stop by themselves when your other sessions end. Changing or turning off your password, turning on two-step sign-in, removing a passkey, and signing out sessions under **Devices** therefore offer to disconnect them too. The box is ticked until you clear it. Leave it ticked if you think that somebody else used your account.

When an owner [requires two-step sign-in](@/auth.md#two-step-sign-in) for a role, connections that were made without it stop, and the list says so. That includes those made after signing in with an identity provider that did not confirm a second step. They work again if the person clears the box while turning it on, or if the owner drops the rule. People who only use the provider sign in with a second step there and connect the app or make the key again. An app that noticed in the meantime may ask to be connected again.

A connection also ends by itself, for example when its person leaves the team or the app was not used for 90 days. All of it is in [one table](@/auth.md#what-ends). One thing is special to apps: when a refresh token is used a second time, the connection ends, because somebody may have copied it.

If a person gets a smaller role, their apps can do less from the next call on. You get a notification, and a mail when [mail is set up](@/governance.md#email), when an app is connected to your account or a key is made.

## Limits

Each connection may make 60 calls in a minute and 1,000 in a day, with up to 100 edits in one call and requests of up to 256 KB. Owners change this under **AI apps**. An app that reaches a limit is told how long to wait.

One person can have 50 connections that work, apps and keys together. The page that asks you says when the list is full.

## Behind a proxy

Pass `/mcp`, `/oauth/authorize`, `/oauth/token`, `/oauth/revoke` and `/.well-known/` on to Gesso together with `/editor/` and `/api/`, and set `GESSO_ORIGIN` to the public https address. Do not put a password or a login page of the proxy in front of `/mcp`: the app cannot get past it.

Your site may still have pages at `/mcp/` or below `/oauth/`. Gesso takes only the addresses above, and shows a browser that opens `/mcp` the page of that name.

## For developers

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
