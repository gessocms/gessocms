+++
title = "Code from other services"
description = "Put a newsletter form, comments or a checkout of another service on a page, in a frame that cannot touch it."
weight = 70
[extra]
group = "Most asked for"
+++

A newsletter, comments, a chat or a shop often come from another service, which gives you an address or some code to paste. Gesso takes them only when an owner lets them in, one by one, with the hosts they may reach. Before that nothing changes: a site without them loads nothing from outside, and its pages stay as they are.

**What we tested.** The three examples below run in our tests in a browser against stand-ins on the same computer. We did not try them with the real services. A service can ask for more hosts, refuse to be shown in a frame, or change its code. Look at the page in a private window before you tell people about it.

## Let something in

1. As an owner, open **Settings → Connections → Code from other services**.
2. Choose **Add one** and give it a name. Your team finds it by this name.
3. Choose what the service gives you:
   - **An address** is a whole page of the service. Gesso shows that page in a frame.
   - **Code to paste** is HTML, often with a script in it. Gesso keeps it in a file of its own and shows that file in a frame. List the hosts it may reach, one in each line, such as `js.example.com`. `*.example.com` stands for all names below `example.com`. All others are blocked.
4. Set the height, and save.

Then open a page in **Build** and choose the name in the list of blocks to add, under **From other services**. Publish as usual. Whoever may change the design can place it; only an owner can see the code and change what it is, also where a [role of your own](@/run/roles.md) may change the settings. A change there reaches all pages that show it. On a site where changes need approval, this one cannot be sent for review: an owner says why it goes ahead without.

Every change is in the [activity](@/run/activity.md), with the hosts.

## A newsletter sign-up

Take the plain HTML form of the service if it has one. It needs no script, and the fewest hosts.

- **Code to paste:** the form, such as `<form action="https://news.example.com/join" method="post">…</form>`.
- **Hosts it may reach:** the host in `action`, here `news.example.com`. Add the hosts of its scripts, pictures and styles if it has any.

After sending, the answer of the service opens in the same frame. If the service refuses to be shown in a frame, that place stays empty although the person is signed up. Add `target="_blank"` to the form then, and the answer opens in a new tab.

## Comments

- If the service has a page of its own for the comments of one address, use **An address**. People can sign in there, as far as their browser lets a frame keep cookies.
- If it has only a script, use **Code to paste** with the hosts from its help. Pasted code has no cookies and no storage, so a service that needs a sign-in may not work this way.

What you let in is the same wherever it stands. Comments that belong to one post each need an entry for each post, so this fits a guest book better than a blog.

## A checkout

The plainest way needs nothing on this page: add a **Button** that leads to the address of your product at the payment service. Many of them refuse to be shown in a frame, and a bank may want a window of its own to confirm a payment. That way always has one.

If the service has a checkout that is meant for a frame, use **An address**. The frame stays with that one host. A payment that goes on at another one has to open a new tab.

## What a frame can and cannot do

| | An address | Code to paste |
| --- | --- | --- |
| Read or change your page | No | No |
| Cookies and storage | Its own, if the browser allows it | None |
| Load from other hosts | What the service allows itself | Only hosts you named |
| Open a new tab | Yes | Yes |
| Lead the whole page elsewhere | No | No |

A frame keeps the height you gave it. If there is more in it, people scroll inside. The editor shows a card in its place, not in its real height, and loads nothing from the service.

Visitors load the frame from the other service, which sees their IP address. Ask them first where your law wants that: with **Load it only after a click** at the block, nothing is loaded before.

## Scripts on every page

Some things have to run on the page itself, such as a chat in a corner. **Such a script can read and change everything on your pages**, also what people type into your forms. Use a frame if one will do.

1. In the same place, under **Scripts on every page**, name the hosts.
2. Paste the script at **Design → Colors and fonts → Icon and web font**, into **Code for the head of every page**: `<script src="https://chat.example.com/widget.js" async></script>`.

Only a `<script>` with an address on a named host gets in. Code between the tags is left out, and the screen says so.

These scripts run only when the website and the editor have different addresses. With one address for both, a script could act in the editor in the name of whoever is signed in, so Gesso leaves it out there. The screen tells you when that is so.

To count visits, choose the service under **Statistics** instead, as [Count visits](@/run/statistics.md) says. That needs no hosts.

## On another host

Pasted code is published as `/embeds/….html`. On a host that takes the headers from `_headers`, such as Netlify or Cloudflare Pages, the rules for all pages count for this file too and block what is in it. **Use an address there, not pasted code.** With your own web server, send that folder with these headers in the place of those for the pages. What the code may load stands in the file itself:

```text
Content-Security-Policy: frame-ancestors 'self'; sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox
X-Frame-Options: SAMEORIGIN
```

`sandbox` keeps the code away from your site also when somebody opens the file by itself. The server of Gesso does all this by itself.

## Turn it off

Take away the check mark at **Let code from other services onto the pages** and save. All of it is gone from the website after that, and the settings stay. Before you publish a page with a block that shows nothing any more, Gesso says so.
