+++
title = "Auth & team"
description = "Passkeys, optional passwords, recovery keys, sessions, RBAC, and invites."
+++

Gesso is passkey-first. The first account to finish setup is the **owner**. Optional passwords, a single-use recovery key, and session management live under **Menu → Account**. Owners manage teammates from **Team** on the dashboard.

Use `http://localhost:4848` locally. A passkey registered for `localhost` will not work on `127.0.0.1`. In production set `--origin` and `--rp-id` before anyone registers; changing them later invalidates existing passkeys.

## Passkeys

Registration and sign-in use WebAuthn discoverable credentials (`residentKey` required, `userVerification` required, attestation `none`, ES256). The server never receives a username on login, so credentials cannot be enumerated that way. Failed sign-in always returns the same 401.

Add a backup under **Account → Passkeys → Add passkey** (up to ten). Removing a lost key requires a different registered passkey and signs out other sessions. There is no email reset.

## Optional password login

Every role may enable a password after signing in with a passkey.

1. Open **Account → Password and recovery**. Note the **account name** (the name chosen at registration; renaming the display name does not change it).
2. Enter a unique password of at least 15 characters twice and confirm with a fresh passkey assertion.
3. Save the recovery key Gesso shows once.

On the sign-in screen, choose **Use a password** and enter the account name and password. Enabling, changing, or disabling a password always requires a passkey assertion bound to the current session. A session cookie alone cannot set a password.

Passwords are stored as salted Argon2id hashes. The process runs at most four hash jobs at once.

## Single-use recovery keys

A recovery key is 256 random bits. The database stores only its SHA-256 digest. **Use a password → Use a recovery key** sets a new password, issues a replacement key, and revokes every session in one transaction. The original passkey stays registered.

If you still have a passkey, sign in with it and set a new password instead. Recovery cannot enroll a new passkey. Passkey-only accounts have no recovery key. Gesso has no email reset flow.

Anyone with the recovery key can reset the password. Treat it like a password.

## Sessions and devices

The session cookie is `__Host-gesso_session`: 256-bit token, SHA-256 stored, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`, 7-day absolute lifetime (no sliding renewal). HTTPS is required except on localhost.

**Account → Devices** lists sessions with a coarse browser/OS label from the User-Agent at sign-in. Labels are hints, never proof of identity. **Sign out session** revokes one device. **Sign out other sessions** (and `POST /api/auth/logout/others`) keeps the current cookie. Changing or disabling a password, recovering with a key, or removing a passkey also revokes other sessions.

`POST /api/auth/logout` revokes the current session and clears the cookie.

## Roles

| Role | Can |
| --- | --- |
| **Owner** | Everything editors can, plus users, invites, renaming the site, reading form submissions, and enabling or disabling traffic measurement. |
| **Editor** | Edit content and design, publish, schedule, comment, and manage media. Cannot change other users. |
| **Viewer** | Read the editor, comments, media library, and public-looking dashboards. Cannot write. Can mark their own notifications read. |

The role is read from the database on every request, so a demotion takes effect immediately. You cannot demote or remove the last owner.

## Team invites

Owners open **Team**, pick **Viewer** or **Editor**, and choose **Create invite link**. Copy the link and share it privately. Each token works once. Default lifetime is 72 hours (API: `ttl_hours` 1–336). Open the link while signed out (`/editor/?invite=<token>`), enter a name, and create a passkey.

A localhost invite only works on the machine running Gesso. For remote teammates, host the editor at a shared HTTPS origin first.

Owners can list unused invites and revoke them from **Team** (`DELETE /api/auth/invites/{id}`). Changing a role is `PATCH /api/auth/users/{id}` with `{ "role": "editor" }`. Removing a user is `DELETE /api/auth/users/{id}`.

## Lockout

Failed passkey and password attempts use in-memory exponential backoff (cleared on process restart):

| Key | Free attempts | Then | Cap | Forgotten after |
| --- | --- | --- | --- | --- |
| Account + IP | 5 | 1 s, doubling | 15 min | 30 min idle |
| IP | 20 | 1 s, doubling | 15 min | 30 min idle |

Pending WebAuthn challenges expire in two minutes, five per IP, 1000 globally.

The HTTP surface is listed in the [API reference](@/api.md#authentication). Production rules are in [Security](@/security.md).
