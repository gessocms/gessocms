+++
title = "Auth & team"
description = "Email and password accounts, two-step sign-in, passkeys, account recovery, sessions, RBAC, and invites."
+++

Gesso uses **email and password** for sign-up and sign-in. The first account to finish setup is the **owner**. Two-step sign-in, WebAuthn passkeys, a single-use recovery key, and session management live under **Menu → Account**. Owners manage teammates from **Team** on the dashboard.

Use `http://localhost:4848` locally. Password login works on that URL. If you later add a passkey, it is bound to `--origin` / `--rp-id`; a key registered for `localhost` will not work on `127.0.0.1`. In production set `--origin` (and `--rp-id` if you use passkeys) before anyone registers.

## Create an account

On first run, Gesso prints its address and a setup token in the terminal. A browser on the same computer does not need the token. From any other computer, or through a proxy or tunnel, setup asks for it. Set `GESSO_SETUP_TOKEN` to choose your own; setup then always asks.

Enter a display name, email, and a password of at least 15 characters. That owner can invite teammates. Teammates who open an invite link choose their own name, email, and password.

Passwords are stored as salted Argon2id hashes. The process runs at most four hash jobs at once. There is no reset by email. See [Lost access](#lost-access) for the ways back in.

## Sign in

The sign-in screen asks for email (or the account name chosen at registration) and password. **Account → Password and recovery** is where you change or disable a password. Save the recovery key Gesso shows once when you set a password.

Changing a password requires either the current password (when no passkey is registered) or a fresh passkey assertion bound to the current session. You cannot disable the password unless at least one passkey remains.

## Two-step sign-in

With two-step sign-in, a password alone is not enough: you also enter a code from an authenticator app on your phone. Any app that supports TOTP works (6 digits, 30 seconds, SHA-1).

1. Open **Account → Two-step sign-in** and enter your password.
2. Scan the QR code, or type the key into the app.
3. Enter the code the app shows.
4. Save the ten recovery codes. Each one signs you in once if you lose the phone. **Get new recovery codes** replaces them.

Turning it on signs out your other devices. Turning it off, or getting new codes, needs your password and a code. Each code works once, and wrong codes count toward the [lockout](#lockout).

The key shared with your phone is stored encrypted, like every [saved secret](@/security.md#secrets-at-rest). Recovery codes are stored as SHA-256 only. A passkey already combines your device with your fingerprint, face or PIN, so signing in with one never asks for a code.

### Require it

Owners choose under **Team → Require two-step sign-in** which roles must use it. People with those roles need a passkey, or a password and a code. Anyone without it sees the setup screen the next time they open Gesso and can do nothing else until it is done. Protect your own account before you require it for owners.

## Optional passkeys

Passkeys are optional. Add them under **Account → Security** (WebAuthn discoverable credentials: `residentKey` required, `userVerification` required, attestation `none`, ES256 or RS256). You can register up to ten. Removing a lost key signs out other sessions.

A session cookie alone cannot enroll a passkey. The first passkey on a password account requires the current password (or a fresh assertion). Adding another, or removing a key that is not the last, requires a different registered passkey. Removing the last passkey is allowed only when password sign-in is enabled.

Production `--origin` and `--rp-id` must be set before anyone registers a passkey; changing them later invalidates those credentials.

Failed passkey sign-in always returns the same 401. The server never receives a username on passkey login, so credentials cannot be enumerated that way.

## Single-use recovery keys

A recovery key is 256 random bits. The database stores only its SHA-256 digest. Creating an account, enabling a password, or **Use a recovery key** issues a replacement key and, on recovery, revokes every session in one transaction. Optional passkeys stay registered.

Anyone with the recovery key can reset the password. Treat it like a password. It does not turn off two-step sign-in.

## Lost access

| You lost | Way back |
| --- | --- |
| Your password | **Use a recovery key** on the sign-in page. |
| Your password and the recovery key | Ask an owner for a reset link. |
| Your phone | A recovery code in place of the app code. |
| Your phone and the recovery codes | Ask an owner for a reset link that also turns off two-step sign-in. |
| Every owner is locked out | `gesso reset-owner` on the server. |

**Reset links.** An owner opens **Team**, chooses **Reset sign-in** next to a member, and shares the link privately. It works once, for 24 hours. Nothing changes until it is used. Then the member chooses a new password, gets a new recovery key, and is signed out everywhere. A newer link replaces an older one, and a link stops working when the member changes the password in the meantime.

**On the server.** Whoever can read the data directory can make a link for an owner, also while Gesso runs:

```sh
gesso reset-owner --data-dir ./data
gesso reset-owner --data-dir ./data --user ada@example.com   # when there are several owners
gesso reset-owner --data-dir ./data --remove-two-factor      # the phone is gone too
docker compose exec gesso /gesso reset-owner                 # in the container
```

It prints a link that works once, for one hour. Making a link, using it, and every change to two-step sign-in is in the audit log.

## Sessions and devices

The session cookie is `__Host-gesso_session`: 256-bit token, SHA-256 stored, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`, 7-day absolute lifetime (no sliding renewal). HTTPS is required except on localhost.

**Account → Devices** lists sessions with a coarse browser/OS label from the User-Agent at sign-in. Labels are hints, never proof of identity. **Sign out session** revokes one device. **Sign out other sessions** (and `POST /api/auth/logout/others`) keeps the current cookie. Changing or disabling a password, recovering with a key, or removing a passkey also revokes other sessions. [AI apps and keys](@/ai-apps.md#disconnect) are not sessions: the same screens offer to disconnect them, and recovering with a key always does.

`POST /api/auth/logout` revokes the current session and clears the cookie.

## Roles

| Role | Can |
| --- | --- |
| **Owner** | Everything, including people, site settings, form responses, mail, webhooks, plugins, deploys, backups, the audit log and permanent deletion. |
| **Editor** | Edit content and design, publish, schedule, review, comment, and manage media and collections. |
| **Contributor** | Edit drafts, upload media, comment, and send changes for review. Cannot publish or delete. |
| **Reviewer** | Comment and decide reviews. Cannot edit. |
| **Viewer** | Read the editor, comments, the media library and the dashboard. Can mark their own notifications read. |

[Roles & review](@/governance.md) has the full permission table. The role is read from the database on every request, so a demotion takes effect immediately. You cannot demote or remove the last owner. A request without the needed permission returns **403**.

## Team invites

Owners open **Team**, pick a role, and choose **Create invite link**. Copy the link and share it privately. Each token works once. Default lifetime is 72 hours (API: `ttl_hours` 1–336). Open the link while signed out (`/editor/?invite=<token>`), enter a name, email, and password.

A localhost invite only works on the machine running Gesso. For remote teammates, host the editor at a shared HTTPS origin first.

Owners can list unused invites and revoke them from **Team** (`DELETE /api/auth/invites/{id}`). Changing a role is `PATCH /api/auth/users/{id}` with `{ "role": "editor" }`. Removing a user is `DELETE /api/auth/users/{id}`.

## Lockout

Failed password, passkey and code attempts use in-memory exponential backoff (cleared on process restart):

| Key | Free attempts | Then | Cap | Forgotten after |
| --- | --- | --- | --- | --- |
| Account + IP | 5 | 1 s, doubling | 15 min | 30 min idle |
| IP | 20 | 1 s, doubling | 15 min | 30 min idle |

Pending WebAuthn challenges expire in two minutes, five per IP, 1000 globally.

The HTTP surface is listed in the [API reference](@/api.md#authentication). Production rules are in [Security](@/security.md).
