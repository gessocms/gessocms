+++
title = "The sites of several clients"
description = "Every client gets an installation of their own. A script sets one up, and one screen shows how all of them are."
weight = 65
[extra]
group = "The server"
+++

**Gesso runs one website. Every client needs an installation of their own**: a program that runs, a folder with its data, a key, a team and two names. There is no installation that holds the sites of several clients, and no account that is good for all of them by itself.

That costs some memory for each client. In return nobody of one client can ever see something of another, one site can be updated, moved or given away without the others, and a mistake stays where it was made. For one brand with many websites that share pages, see [One brand, many websites](@/run/brand-network.md).

## One more on your server

First put [one site on the internet](@/run/internet.md), as that page says. Its image is used for all of them. Then, for each client, with the name of the editor and the name of the website:

<!-- not run: writes into the source; crates/gesso/tests/deploy.rs runs a copy -->
```sh
deploy/new-site.sh cms.client.example www.client.example
```

It writes two files into `deploy/sites/cms.client.example/` and starts nothing:

- `.env` with the next free port, a new key and a setup token. Only you can read it.
- `Caddyfile` with both names.

Then it shows the commands that start the site and tell Caddy about it. Look at them and run them yourself. It never replaces a file.

- **Save the key** of each site in your password manager, under the name of the client.
- **Set up [backups](@/run/backup.md)** in each site. They are separate too.
- **Update one after the other.** Each has its own container: name its `.env` in the command that the script showed.

What has been tried: the script itself, and that Docker Compose accepts what it writes, on one computer. The commands it shows have not been run on a real server.

## See how all of them are

One installation can show the others: that of your agency, or any other. Nothing of it runs or appears before you add a site.

1. **At the client, make an API key**
   Under **Settings**, then **Connections**, then **API keys**, choose only **Read the menu and redirects**. A key that may do more is refused.
2. **At the agency, add the site**
   Under **Settings**, then **Connections**, then **Other sites**: a name, the address of the editor, and the key.

The list shows the version, when something was published last, when the last backup was made there, and how many drafts wait for a review. The sites are asked while somebody has the screen open, and at no other time. A backup that something else makes, such as a copy of the disk, is not known to Gesso and does not count.

**Manage** says who of your team sees a site. For them, **Other sites** stands in the menu. Only owners change the list.

## One sign-in

The people on the list can sign in at the client with their account at the agency. For the client, the agency is an [identity provider](@/run/identity-provider.md) like any other.

1. **At the agency**, open the site under **Other sites**, then **Manage**, and choose **Turn on one sign-in**. It shows an issuer, a client ID and a secret, the secret only once.
2. **At the client**, an owner opens **Settings**, then **People**, then **Sessions and identity provider**, sets up a provider and enters the three.
3. **At the client**, decide who gets in: invite people, or give new people a role there. Somebody who has an account there already signs in as before and connects it under **Account**.

From then on, **Open** leads straight into the editor of the client.

### Who trusts whom with what

- **The agency can only read how the client is.** Its key opens the menu, the redirects and the state of the site. It cannot change anything. The client sees when the key was used last and can delete it at any time.
- **The client believes the agency about who somebody is, and nothing else.** Whether they have an account and what they may do is decided at the client. The agency sends no role.
- **No password is shared.** The client has a secret of its own for asking. Whoever has it cannot sign in with it, and it is worth nothing at another client.
- **An answer goes only to the address on the list**, works once and for one minute.
- **It is in the audit log.** The agency writes down every sign-in elsewhere and every change to the list, the client every sign-in.
- **Protect the accounts of the agency.** Whoever takes one over gets into the clients it is on the list of. Ask for [two-step sign-in](@/run/sign-in.md#ask-everybody-for-it) at the agency. The client can also accept only people who confirmed a second step.

### End it

| To end | Do this | What happens |
| --- | --- | --- |
| The access of one person | At the agency, take them off the list or remove their account | They cannot sign in there again. **A session that is open at the client goes on** until the client asks the provider again, after 12 hours unless you chose another time there. |
| The access of one person at once | At the client, remove them under **People** | Their sessions there end now. |
| One sign-in for a client | At the agency, **Turn it off**, or at the client, remove the provider | Nobody comes in that way. The client keeps the accounts. |
| Reading the state | At the client, delete the API key | The list says that the key is not accepted. |

### Limits

- A client has one identity provider. If they already use Google or Microsoft for their own people, they cannot use the agency as well. Then leave one sign-in off: **Open** leads to their sign-in page.
- The client reaches the agency over https. If one of them is on a private network, start both with [`--allow-local-sso`](@/run/settings.md).
- When the agency cannot be reached, nobody signs in with it. An owner at the client should keep a password or a passkey.
- Tried between two installations on one computer. It has not been tried between two real servers yet.
