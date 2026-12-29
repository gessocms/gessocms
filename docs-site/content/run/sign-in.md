+++
title = "Protect your account"
description = "Add a second step to your password, or sign in with your fingerprint. End sessions on other devices."
weight = 47
[extra]
picture = "Two-step sign-in being set up, with the code to scan"
caption = "Any authenticator app that shows six digits works."
group = "People and access"
+++

1. **Open your name in the menu, then Two-step sign-in**
   Enter your password.
2. **Scan the code with an authenticator app**

<!-- picture -->

3. **Enter the six digits that it shows**
4. **Save the ten recovery codes**
   Each one lets you in once if your phone is gone.

Your other devices are signed out. A **passkey** does both in one step: add it under **Passkeys**, at the same place. It uses your fingerprint, your face or a PIN.

## Ask everybody for it

Owners choose under **Settings → People → Require two-step sign-in** which roles must use it. People with those roles need a passkey, a password and a code, or an identity provider that confirms a second step. What counts is how somebody signed in, not what their account could do: a session that began without a second step stops the moment the rule or a new role asks for one, and so do the AI apps and keys made in it. The person then sees what helps them: set up an authenticator app, sign in again with the passkey they have, or sign in with the provider again. Who has none of these needs a [reset link](@/run/lost-access.md#good-to-know). Protect your own account before you require it for owners.

## See where you are signed in

**Account → Devices** lists sessions with their last use, how you signed in, and a coarse browser/OS label from the User-Agent at sign-in. Labels are hints, never proof of identity. **Sign out session** revokes one device. **Sign out other sessions** (and `POST /api/auth/logout/others`) keeps the current cookie. Changing or disabling a password, recovering with a key, or removing a passkey also revokes other sessions. AI apps and keys are not sessions, see [Work with Claude or ChatGPT](@/write/claude.md#disconnect-an-app): the same screens offer to disconnect them, and recovering with a key always does.

**Sign out everywhere** ends all of them, this one included. An owner can do it for a member under **Settings → People → Reset sign-in**, which also disconnects that person's AI apps and keys and ends reset links they made. It does not change how they sign in.

When your account is used in a browser it was not used in before, your other sessions ask whether it was you, and you get an email if [email](@/run/mail.md#what-it-is-used-for) is set up. **No, sign it out** ends every session of that browser and disconnects your AI apps and keys, because whoever it was could have made one. Then choose a new password. Browsers are told apart by a random cookie, `__Host-gesso_browser`, that is stored as a hash and signs nobody in. Clearing cookies makes a browser new.

## If it went wrong

- **The code is refused.** The clock of the phone or the server is wrong. Set the phone to automatic time.
- **You have too many wrong attempts.** Wait. The time grows from one second to 15 minutes.
- **The phone is gone.** Use a recovery code, or see [Get back into your account](@/run/lost-access.md).
- **A passkey does not work.** It belongs to one address. The editor has another one now, or you opened `127.0.0.1` instead of `localhost`.

## Passkeys

Passkeys are optional. Add them under **Account → Passkeys** (WebAuthn discoverable credentials: `residentKey` required, `userVerification` required, attestation `none`, ES256 or RS256). You can register up to ten. Removing a lost key signs out other sessions.

A session cookie alone cannot enroll a passkey. The first passkey on a password account requires the current password (or a fresh assertion). Adding another requires one that is registered already. Removing one while others are left requires one of those others. Removing the last passkey is allowed only when password sign-in is enabled.

Production `--origin` and `--rp-id` must be set before anyone registers a passkey; changing them later invalidates those credentials.

Failed passkey sign-in always returns the same 401. The server never receives a username on passkey login, so credentials cannot be enumerated that way.

## Passwords and sessions

Passwords are stored as salted Argon2id hashes. The process runs at most four hash jobs at once, and two for one address or browser. See [Get back into your account](@/run/lost-access.md#good-to-know) for the ways back in.

Changing a password requires either the current password (when no passkey is registered) or a fresh passkey assertion bound to the current session. You cannot disable the password unless at least one passkey remains.

The session cookie is `__Host-gesso_session`: 256-bit token, SHA-256 stored, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`, HTTPS is required except on localhost.

A session ends 7 days after the sign-in, and earlier when nobody used it for 3 days. Owners change both under **Settings → People → Sessions and identity provider**: 15 minutes to 90 days without use, one hour to 90 days in all. A shorter time also ends sessions that are open now. Use is what a person does in the editor: typing, clicking, moving the pointer, scrolling, also in the canvas and in previews. What a tab saves or asks for by itself does not count. Scrolling inside a PDF counts from the click into it, and again when the pointer leaves it.

Turning it on signs out your other devices. Turning it off, or getting new codes, needs your password and a code. Each code works once, and wrong codes count toward the [lockout](#lockout).

The key shared with your phone is stored encrypted, like every [saved secret](@/run/security.md#secrets-at-rest). Recovery codes are stored as SHA-256 only. A passkey already combines your device with your fingerprint, face or PIN, so signing in with one never asks for a code.

## Lockout

Failed password, passkey and code attempts use in-memory exponential backoff (cleared on process restart):

| Key | Free attempts | Then | Cap | Forgotten after |
| --- | --- | --- | --- | --- |
| Account + caller | 5 | 1 s, doubling | 15 min | 30 min idle |
| Caller | 20 | 1 s, doubling | 15 min | 30 min idle |

A caller is an IP address, or a browser in which this account signed in before (see [a new browser](#see-where-you-are-signed-in)). So strangers behind the same address cannot lock you out of the browser you use. The limits are the same for both. Wrong codes of two-step sign-in count for the account from all addresses together, and separately for each of its own browsers.

Whoever opens a valid invitation or reset link, or signs in with a passkey, does not wait for the lock of their address.

Pending WebAuthn challenges expire in two minutes, five per caller, 1000 globally. A sign-in at an identity provider has ten minutes, ten per caller. When there are too many, those of unknown callers go first. The lock for passwords has no part in it, because there is nothing to guess: only codes the provider refuses count, up to a pause of one minute. An answer nobody asked for is turned away without being counted.

Failed attempts are in the audit log. Repeated ones from one address are one entry with their number, and after 200 entries the rest is one entry for all.
