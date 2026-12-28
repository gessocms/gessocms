+++
title = "Forms and messages"
description = "Make a form, put it on a page, and read what people send."
weight = 42
[extra]
picture = "The messages of a form, newest first, with one that is new"
caption = "A dot marks what you have not read yet."
group = "Set it up"
+++

1. **Open Messages and choose New form**
   As long as the site has no form, find **Messages** with the search at the top.
2. **Add the questions**
3. **Put it on a page**
   Add the block **Form**, or the section **Contact form**, and choose your form. Then publish the page.
4. **Read the messages**
   Under **Messages**, the newest first.

<!-- picture -->

5. **Get a mail for each one**
   In the settings of the form, once the site [can send mail](@/run/mail.md).

## Delete messages after a while

To limit how long you keep personal data, set **Delete messages after (days)** in the form settings, from 1 to 3650. Gesso checks every hour. Leave it empty to keep messages until you delete them. Copies that already left the server, by email, webhook or export, are not affected, and neither are older backups.

## If it went wrong

- **Visitors do not see the form?** No form is chosen in the block, or it is closed.
- **It says that the message cannot be sent?** The website is on another host than Gesso. Add its address to the allowed origins in the settings of the form.
- **Too much spam?** Every form has a hidden trap. You can also turn on Cloudflare Turnstile in its settings.
- **You do not see the messages?** Owners read them, and [editors whom an owner lets do it](@/run/roles.md#may-read-form-messages).

## Read, export and delete

**Messages** shows what came in through all forms, the newest first. A dot marks what you have not read, and the number in the menu says how many those are. It is your own: what somebody else reads stays new for you. Open a message to read it whole, to answer by mail or to delete it. **Mark all as read** clears the number. Tick messages to mark or delete several.

Below the messages are the forms. **Read messages** beside a form shows only what came in through it. Its **⋯** menu has the settings, **Download as a table** for a CSV file, **Delete all messages** and **Delete form**, which removes the form with its messages. Only owners and [editors whom an owner lets do it](@/run/roles.md#may-read-form-messages) can read and delete messages. A deleted message is also removed from webhook deliveries that Gesso still stores. Exports and deletions are in the audit log.

## Details

**Messages → New form**. Up to 30 fields (`text`, `email`, `textarea`, `select`, `checkbox`, `tel`, `url`, `number`), 100 forms per site. Share the public link from the **running** Gesso process (`GET /forms/{id}`). Anyone with the link can POST while the form is active. Closing a form stops submissions and keeps existing rows. Owners and editors can create and close forms.

The form, its error messages and the thank-you page have the theme, header, menu, footer and language of the published site, and a way back to it. They change when the site is published, like its pages. While nothing is published, or when the site is not the one this server publishes, they use the default theme. Gesso has its own words in every language that the site settings offer, and uses English for others. Analytics and other code of your site stay off these pages, because of what people type there.

Fields that may stay empty are marked as optional. A drop-down list starts without a choice, and number fields take decimals. If something is wrong, the form comes back with everything that was typed and a message at each field.

Whoever can read messages can **Download as a table**, a CSV file. A static export cannot receive responses; keep Gesso reachable (behind your proxy) if you need the inbox.

Field limits: text 500 characters, email 254, textarea 1000, select option 80, tel 32, URL 2048, number 40. Public POST is `application/x-www-form-urlencoded` with `field0`…`fieldN`. CSRF tokens are not required. `Origin` (or `Referer` if Origin is absent) must match `GESSO_ORIGIN`, this Host, the site domain, or origins listed in form settings.

Each form includes a hidden honeypot. Optional Cloudflare Turnstile, allowed origins and email notices (Resend or SMTP) are per form under **Settings**. Only an owner sees or changes them. Changing the SMTP host, port or username clears the saved password; enter it again for the new server. Submissions are never deleted to make room: a form stops accepting responses at its cap (default 100,000) with HTTP 507. Per-IP and per-form rate limits return 429.
