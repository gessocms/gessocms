+++
title = "Invite your team"
description = "Make a link for each person and choose what they may do."
weight = 29
[extra]
picture = "The screen People with an invitation being made for an editor"
caption = "The link works once and is shown once."
group = "Every site"
+++

1. **Open Settings, then People**
2. **Choose a role**
   **Editor** writes and publishes. **Contributor** writes, and somebody else publishes. [Who may do what](@/run/roles.md).

<!-- picture -->

3. **Choose Create invite link, then Copy link**
   Send it to the person yourself, and to nobody else. It works once, within 72 hours.
4. **The person opens it**
   They enter their name, mail address and password, or use the account of your [identity provider](@/run/identity-provider.md).

For an editor, tick **May change the design** only if they should also see the screens for colors, layouts and content types.

## Change a role, or remove somebody

Both stand beside the person. A new role counts from their next click. Removing somebody ends their sessions, apps and links: [what ends when](@/run/what-ends.md).

## If it went wrong

- **The link opens nothing on another computer.** It begins with `localhost`. The editor needs [an address on the internet](@/run/internet.md) first.
- **The link is over, or was used.** End it under **People** and make another one.
- **You sent it to the wrong person.** Choose **Revoke** beside the open invitation. Was it used already? Then remove that member.

## Good to know

Owners open **Settings → People**, pick a role, and choose **Create invite link**. Copy the link and share it privately. The page behind it says who invites to which site and in which role. Each token works once. What you write in **Who is it for?** stays with the team and tells open invitations apart. Default lifetime is 72 hours (API: `ttl_hours` 1–336). Open the link while signed out (`/editor/?invite=<token>`), enter a name, email, and password.

Owners can list unused invites and revoke them from **Settings → People** (`DELETE /api/auth/invites/{id}`). Changing a role is `PATCH /api/auth/users/{id}` with `{ "role": "editor" }`. Removing a user is `DELETE /api/auth/users/{id}`.
