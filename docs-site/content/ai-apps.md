+++
title = "AI apps"
description = "Connect Claude, ChatGPT or another app to your site, decide what it may do, and take it away again."
+++

An AI app that speaks the Model Context Protocol (MCP) can work with your site. You connect it once in your browser, and it then acts for you: never with more rights than you have.

This is not the [AI tab](@/ai.md). The AI tab sends your prompt to a provider with your own API key. Here the app comes to Gesso, with the subscription you already have, and Gesso sends nothing to anybody by itself.

## What an app can do

This version has one tool, **Site overview**. It reads the name of the site, the menu, the pages with their addresses and whether they are live, and the collections with their fields and number of entries. An app cannot read the text of pages yet, and it cannot change anything.

An app never gets messages from visitors, passwords, or the people in your team.

Connections have a level. There are three, and a level is offered once there is a tool that needs it. Today that is only **Look**.

| Level | What it allows |
| --- | --- |
| Look | Read about the site, drafts too. |
| Suggest changes | Suggest changes that a person keeps or discards. |
| Suggest, and publish what people kept | Also publish what a person has kept. |

## Connect one

Open **AI apps** in the menu. Everybody with an account on the site can connect apps for themselves.

1. Copy the address. It is the address of your editor with `/mcp` at the end. Gesso checks whether the address answers and says what is wrong if it does not.
2. Paste it in the app. [Claude](https://claude.com/docs/connectors/custom/add-unlisted.md) calls it a custom connector, [ChatGPT](https://developers.openai.com/api/docs/guides/developer-mode.md) has it in developer mode. For [Claude Code](https://code.claude.com/docs/en/mcp.md):

   ```bash
   claude mcp add --transport http gesso 'https://cms.example.com/mcp'
   ```

3. The app opens a page of your editor. It shows who is asking and where you go afterwards. Sign in if you are asked to, choose a level and press **Connect**.

The name on that page is what the app calls itself. The address under it is where its description came from, and that part is checked. Any program on your computer can use any name, so the page warns you when the app runs there.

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

Some apps and scripts cannot sign in through a browser. Make a key under **AI apps** and let them send it as `Authorization: Bearer gso_...`. A key has a level and ends after 30 days, 90 days, a year, or never. It is shown once. Treat it like a password.

## Disconnect

**AI apps** lists your connections with the level and the day of the last call. **Disconnect** works at once. People who may manage the team see and end the connections of everybody.

A connection also ends when:

- its person leaves the team, or resets their password with a recovery link or key;
- the app was not used for 90 days (keys have their own end instead);
- a refresh token is used a second time, which can mean that somebody copied it;
- a backup is restored.

If a person gets a smaller role, their apps can do less from the next call on. You get a notification, and a mail when [mail is set up](@/governance.md#email), when an app is connected to your account.

## Limits

Each connection may make 60 calls in a minute and 1,000 in a day, with requests of up to 256 KB. Owners change this under **AI apps**. An app that reaches a limit is told how long to wait.

## Behind a proxy

Pass `/mcp`, `/oauth/` and `/.well-known/` on to Gesso together with `/editor/` and `/api/`, and set `GESSO_ORIGIN` to the public https address. Do not put a password or a login page of the proxy in front of `/mcp`: the app cannot get past it.

## For developers

`POST /mcp` answers in plain JSON, without a stream and without sessions. It speaks the revisions `2026-07-28` (with `server/discover`) and `2025-11-25`, `2025-06-18` and `2025-03-26` (with `initialize`). Methods: `ping`, `tools/list`, `tools/call`.

Sign-in is OAuth 2.1 with PKCE (S256). An app identifies itself with the https address of a [client metadata document](https://datatracker.ietf.org/doc/draft-ietf-oauth-client-id-metadata-document/); there is no registration endpoint and no client secret.

| Path | Purpose |
| --- | --- |
| `/.well-known/oauth-protected-resource/mcp` | Which server issues tokens |
| `/.well-known/oauth-authorization-server` | Its endpoints |
| `/oauth/authorize` | Sends the person to the editor |
| `/oauth/token` | Codes and refresh tokens |
| `/oauth/revoke` | Ends a connection |
