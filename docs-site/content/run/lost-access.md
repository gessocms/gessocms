+++
title = "Get back into your account"
description = "What to do when a password, a phone or every owner's access is gone."
weight = 48
[extra]
picture = "The sign-in page with the ways to choose a new password"
caption = "The recovery key was shown when you made your account."
group = "People and access"
+++

| You lost | Way back |
| --- | --- |
| Your password | **Forgot your password?** on the sign-in page, where the site can send mail. **Use a recovery key** always works. |
| Your password and the recovery key | Ask an owner for a reset link. |
| Your phone | A recovery code in place of the app code. |
| Your phone and the recovery codes | Ask an owner for a reset link that also turns off two-step sign-in. |
| Every owner is locked out | `gesso reset-owner` on the server. |

1. **Open the sign-in page and choose Forgot your password?**
   It is there when the site can send mail. The link in the mail works for one hour.
2. **Or choose Use a recovery key**
   Enter the key and a new password. You get a new key: save it.

<!-- picture -->

3. **Or ask an owner for a reset link**
   Under **Settings**, then **People**, they choose **Reset sign-in** beside your name.

## When no owner can sign in

Whoever can reach the server makes a link there. Gesso may be running.

```sh
gesso reset-owner --data-dir ./data
gesso reset-owner --data-dir ./data --user ada@example.com   # when there are several owners
gesso reset-owner --data-dir ./data --remove-two-factor      # the phone is gone too
```

In the container:

<!-- not run: needs the containers of deploy/docker-compose.yml -->
```sh
docker compose -f deploy/docker-compose.yml exec gesso /gesso reset-owner
```

It prints a link that works once, for one hour. While an identity provider is required, this owner can also sign in without it from then on, even if nobody uses the link. The command says so, and it is in the audit log. Change it under **Settings → People** when it is not needed any more. Making a link, using it, and every change to two-step sign-in is in the audit log.

## If it went wrong

- **No mail comes.** Look at the spam folder. The page gives the same answer for every address, also for one that has no account.
- **The link is over.** Ask for a new one. A newer link ends the older one.
- **It still asks for a code.** Ask for a link that also turns off two-step sign-in.

## Good to know

**By mail.** Once the site [can send mail](@/run/mail.md#what-it-is-used-for), the sign-in page offers **Forgot your password?**. The link in the mail works once, for one hour. The answer on the page is the same for every address, so it tells nobody who has an account here, and it takes the same time. One account gets at most one such mail a minute, and five an hour. The new password signs out every browser, a second mail says that it was changed, and two-step sign-in stays on. Where people have to sign in with an identity provider, the mail says that instead of sending a link. An account that has a passkey and no password gets no link either: the mail says to use the passkey, or to ask an owner for a link. Whoever can read somebody's mail can choose their password this way, so use two-step sign-in for owners, or switch it off under **Settings → People → Sessions and identity provider → Forgotten passwords**. Recovery keys and `gesso reset-owner` do not depend on it.

**Reset links.** An owner opens **Settings → People**, chooses **Reset sign-in** next to a member, and shares the link privately. It works once, for 24 hours. Nothing changes until it is used. Then the member chooses a new password, gets a new recovery key, and is signed out everywhere. A newer link replaces an older one, and a link stops working when the member changes the password in the meantime. While it is open, **People** shows it beside the member, with who made it, and every owner can end it with **End link**. It also ends [with the access of the owner who made it](@/run/what-ends.md).

When an [identity provider](@/run/identity-provider.md) is set up, the link can also connect it to the account. The old password stops working then. An owner who has to keep a password as a way in chooses a new one instead.

A recovery key is 256 random bits. The database stores only its SHA-256 digest. Creating an account, enabling a password, or **Use a recovery key** issues a replacement key and, on recovery, revokes every session in one transaction. Optional passkeys stay registered.

Anyone with the recovery key can reset the password. Treat it like a password. It does not turn off two-step sign-in.

If you forget your password and still have a passkey, sign in with it and set a new password. If you have the recovery key, choose **Use a recovery key**. Enter the key and a new password, save the replacement key, then sign in with the new password.

Resetting with a key signs out every session. Changing or disabling your password from Account signs out other sessions. **Sign out other sessions** also works without changing your password.
