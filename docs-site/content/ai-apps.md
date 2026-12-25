+++
title = "AI apps"
description = "Connect Claude, ChatGPT or another app to your site, decide what it may do, and take it away again."
+++

An AI app that speaks the Model Context Protocol (MCP) can work with your site. You connect it once in your browser, and it then acts for you: never with more rights than you have.

This is not the [AI tab](@/ai.md). The AI tab sends your prompt to a provider with your own API key. Here the app comes to Gesso, with the subscription you already have, and Gesso sends nothing to anybody by itself.

## What an app can do

This version has one tool, **Site overview**. It reads the name of the site, the menu, the pages with their addresses and whether they are live, and the content types with their fields and number of items. An app cannot read the text of pages yet, and it cannot change anything.

An app never gets messages from visitors, passwords, or the people in your team.

Connections have a level. There are three, and a level is offered once there is a tool that needs it. Today that is only **Look**.

| Level | What it allows |
| --- | --- |
| Look | Read about the site, drafts too. |
| Suggest changes | Suggest changes that a person keeps or discards. |
| Suggest, and publish what people kept | Also publish what a person has kept. |

## Look at a suggestion

What an app suggests waits on **Home** and in the bell of everybody who can edit, such as "Claude suggests 2 changes". Nothing has changed on your site until somebody keeps it. **Review** opens one screen with

- the note of the app, its name, and who asked it;
- every new address outside your site in full: links, embeds, pictures and redirects. That is how a page takes words of its readers elsewhere, so read these first;
- each page with the words before and after. **Show it on the page** draws both next to each other, for a desktop or a phone.

**Keep** puts the change of a page into its draft, **Discard** drops it, and **Keep all** and **Discard all** do so for every page. With the right to publish you also get **Keep and publish**. It publishes the pages that are public already and that bring no question. The others stay drafts, and each says why. A site that asks for approval still asks. **Take it back** ends what you kept, as long as nobody wrote on top.

When somebody changed the same text after the app had read it, that place shows both texts. **Keep all** leaves the text of your colleague alone. You can use the text of the app there, one page at a time.

**Reply** leaves a note that the app reads the next time it asks. A suggestion that nobody keeps expires after 30 days. A new page that the app made then goes to the trash, unless somebody has edited it.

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

Each connection may make 60 calls in a minute and 1,000 in a day, with requests of up to 256 KB. Owners change this under **AI apps**. An app that reaches a limit is told how long to wait.

One person can have 50 connections that work, apps and keys together. The page that asks you says when the list is full.

## Behind a proxy

Pass `/mcp`, `/oauth/authorize`, `/oauth/token`, `/oauth/revoke` and `/.well-known/` on to Gesso together with `/editor/` and `/api/`, and set `GESSO_ORIGIN` to the public https address. Do not put a password or a login page of the proxy in front of `/mcp`: the app cannot get past it.

Your site may still have pages at `/mcp/` or below `/oauth/`. Gesso takes only the addresses above, and shows a browser that opens `/mcp` the page of that name.

## For developers

`POST /mcp` answers in plain JSON, without a stream and without sessions. It speaks the revisions `2026-07-28` (with `server/discover`) and `2025-11-25`, `2025-06-18` and `2025-03-26` (with `initialize`). Methods: `ping`, `tools/list`, `tools/call`. `GET /mcp` with `Accept: text/event-stream` answers 405, because there is no stream to open.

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
