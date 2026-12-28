+++
title = "Work with Claude or ChatGPT"
description = "Let an app that you use already read your site and suggest changes. You keep or discard each one."
weight = 6
[extra]
picture = "The review of a change that Claude suggests, with the old and the new price"
caption = "Visitors see nothing of it until you keep and publish it."
group = "Every day"
+++

1. **Copy the address for apps**
   Owners open **Settings**, then **AI** and **AI apps**. Everybody else finds **AI apps** under their own name.
2. **Paste it in the app**
   [Claude](https://claude.com/docs/connectors/custom/add-unlisted.md) calls it a custom connector, [ChatGPT](https://developers.openai.com/api/docs/guides/developer-mode.md) has it in developer mode.
3. **Choose what the app may do, then Connect**
   The app opens a page of your editor for that. **Suggest changes** is chosen for you.
4. **Ask the app for a change**
   For example: “Raise the price of ten roses to €15 everywhere.”
5. **Look at what it suggests**
   It waits on **Home**. **Review** shows each page before and after.

<!-- picture -->

6. **Choose Keep or Discard**
   What you keep is in the draft. **Keep and publish** puts it online as well.

Never tried with a real account yet: connecting has been tested with programs that behave like these apps, not with Claude or ChatGPT themselves.

## What the app may do

| Level | What it allows |
| --- | --- |
| Look | Read the site, drafts too. |
| Suggest changes | Suggest changes that a person keeps or discards. Chosen for you. |
| Suggest, and publish what people kept | Also publish what a person has kept, on pages and entries that visitors see already. The first time, a person publishes them. Offered only to people who may publish. |

An app never gets messages from visitors, passwords, or the accounts of your team. It reads the name of a colleague only where that person answered one of its suggestions or changed the same place. It cannot delete anything for good, import, change settings or change the fields of a collection, and it does not see private comments of others.

## Read a suggestion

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

## Disconnect an app

**AI apps** lists your connections with where the app signed in and was described, when it was connected, its level and the day of the last call. **Disconnect** works at once. People who may manage the team see and end the connections of everybody.

Apps and keys have access of their own, so they do not stop by themselves when your other sessions end. Changing or turning off your password, turning on two-step sign-in, removing a passkey, and signing out sessions under **Devices** therefore offer to disconnect them too. The box is ticked until you clear it. Leave it ticked if you think that somebody else used your account.

When an owner [requires two-step sign-in](@/run/sign-in.md#passwords-and-sessions) for a role, connections that were made without it stop, and the list says so. That includes those made after signing in with an identity provider that did not confirm a second step. They work again if the person clears the box while turning it on, or if the owner drops the rule. People who only use the provider sign in with a second step there and connect the app or make the key again. An app that noticed in the meantime may ask to be connected again.

A connection also ends by itself, for example when its person leaves the team or the app was not used for 90 days. All of it is in [one table](@/run/what-ends.md). One thing is special to apps: when a refresh token is used a second time, the connection ends, because somebody may have copied it.

If a person gets a smaller role, their apps can do less from the next call on. You get a notification, and a mail when [mail is set up](@/run/mail.md#what-it-is-used-for), when an app is connected to your account or a key is made.

## If it went wrong

- **The app cannot reach your site.** Claude on the web and ChatGPT run on other computers and cannot see `localhost`. Your site has to be [on the internet](@/run/internet.md), or you use an app on the same computer.
- **Gesso says that the address does not answer.** The screen says what is wrong. Behind a web server, [some addresses have to be passed on](@/run/proxy.md#ai-apps).
- **You kept something by mistake.** **Take it back** in the review ends what you kept.
- **The app says it has to wait.** It reached the limit for a minute or a day. Owners change it under **AI apps**.

## What happens to a suggestion

Everything an app suggests belongs to a change with one sentence about its purpose. Nothing that visitors see is different until a person keeps it.

- **Pages and items** get suggestions. When you keep them they are in the draft, and you publish it as always. If you wrote in the same place in the meantime, you are asked which text stays.
- **New pages and items** are real drafts, marked as made by the app and not read yet.
- **Menu, design and redirects** have no draft, so visitors see them as soon as somebody keeps them. That person needs the right to change the menu, the design or to publish. If your site asks for an approval, keeping a menu or a design sends a request for one, and a redirect needs an owner who gives a reason.
- **A page that goes to the trash** can leave its address to a redirect in the same change. Both happen when you keep them together. Taking them back restores the page as a draft and ends the redirect.
- **Pictures** can come from the app itself or from an address on another site. Gesso does not ask that address when the change is suggested or read, only when somebody keeps it or asks to see the picture. Files of a change that nobody kept leave the library again.

A change that nobody has decided about ends after 30 days. Drafts it made go to the trash then, unless somebody has written in them. A connection can have 20 changes open. Every change is in the activity list with the person and the app.

An app cannot publish a change before a person has kept it, and not when the same draft holds an edit by somebody else. It never goes past an approval that your site asks for.

## About the page that asks you

The name on that page is what the app calls itself. The address under it is where its description came from, and that part is checked. Any program on your computer can use any name, so the page warns you when the app runs there.

If you have connected the same app before, the page offers to replace that connection. For an app on the web this is preselected. For one on a computer it is not, because the app on your other computer would lose access.

When an app asks in a way Gesso cannot answer, the page says so and stays open. It shows where the app wants you to go, and you decide whether to go there.

For a key instead of a sign-in, for apps on your own computer and for what programs need to know, see [Tools for AI apps](@/build/ai-tools.md).
