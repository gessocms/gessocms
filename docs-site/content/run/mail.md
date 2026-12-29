+++
title = "Let the site send mail"
description = "For answers to comments, forgotten passwords and new messages. Mail is off until you set it up."
weight = 41
[extra]
picture = "The mail settings with a server filled in"
caption = "After saving you can send yourself a test."
group = "Set it up"
+++

1. **Open Settings, then Connections and Mail**
2. **Enter your mail server**
   Your mail provider has the data: name, port, user and password. Or use a key of [Resend](https://resend.com).

<!-- picture -->

3. **Send the test**
   It goes to your own address.

## What it is used for

Email is off until an owner sets it up under **Settings → Connections → Mail**, with an SMTP server or a Resend API key. **Send a test to me** checks the settings. Messages wait in a queue. A failed message is tried again after 1 minute, 5 minutes, 30 minutes, 2 hours and 6 hours, and is then listed under **Delivery** with the error for 30 days. What no longer applies when its turn comes is dropped: the member has left or may not see it any more, the page is in the trash, the review was decided.

Each person chooses under **Account → Email notifications** what to receive: mentions, comments, reviews and scheduled pages. These are on by default, but nobody gets mail before the owner enables it. Whoever can read form messages can add one for each new form response, which is off by default. That message names the form and does not contain the answers. The mail that a form itself sends to an address in its settings is tried once and does not wait in the queue. The answers are under **Messages** in any case.

Comments of guests with a [preview link](@/write/show-a-draft.md#what-you-can-choose) come at most once an hour for each site: the first at once, and those of the next hour together, with what you have read in the editor left out.

## If it went wrong

- **The test fails.** The screen shows the answer of the server. Often the port does not fit: 465, or 587 for most others.
- **A mail server in your own network is refused.** An owner cannot enter one. Whoever runs the server can, see below.
- **Mails arrive as spam.** Your provider says which records the domain needs (SPF and DKIM).
- **One mail did not arrive.** The same screen lists failed messages with the error.

## For whoever runs the server

Set these to let every site send mail without settings of its own. It is used for notifications and for links to a [new password](@/run/lost-access.md#good-to-know).

```sh
GESSO_MAIL_FROM=cms@example.com
GESSO_SMTP_HOST=mail.example.com
GESSO_SMTP_USERNAME=cms@example.com
GESSO_SMTP_PASSWORD=...
```

Or `GESSO_RESEND_API_KEY` in place of the SMTP lines. Unlike a mail server entered in the editor, this one may be on the same machine or in a private network, and `GESSO_SMTP_PLAIN=true` allows it without encryption there. The editor shows the owner only the address mail comes from. What an owner enters under **Settings → Connections → Mail** comes first, and they can turn mail off.

Whoever runs the server can set up mail for it once, with [`GESSO_MAIL_FROM`](#for-whoever-runs-the-server). Then mail works without any settings here, and **The mail of this server** is what **Send with** says. Choose SMTP or Resend to use your own, or turn mail off for this site. What you enter for the site always comes first.

The mail server of a site has to be a public host: a private, loopback or link-local address is refused. The one of the whole server may be on the same machine.
