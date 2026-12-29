# Security policy

## Reporting a vulnerability

Please don't open a public issue for a security problem.

Use GitHub's private vulnerability reporting:
[Report a vulnerability](https://github.com/gessocms/gessocms/security/advisories/new).
Only the maintainers can see it.

Include what you found, how to reproduce it, the version or commit, and what an attacker could do. We'll reply within a few days and keep you posted until it's fixed. If you want credit, tell us how you'd like to be named.

## Supported versions

Security fixes land on `main` and in a new patch release of the newest minor version. Before 1.0 there is no second supported line. See [docs/RELEASING.md](docs/RELEASING.md).

There is no release yet. To hear of the first one and of every fix after it, put this address into a feed reader:

    https://github.com/gessocms/gessocms/releases.atom

GitHub can also write to you: **Watch**, **Custom**, then **Releases** and **Security alerts**. And an owner can let Gesso itself [look once a day](https://docs.gessocms.com/run/update/#hear-of-a-new-version). That is off until somebody switches it on, and tells nobody anything about the site.

## How we think about security

- The public site is finished files. If only those are served, from [a host](https://docs.gessocms.com/run/hosts/) or by a web server from the [published folder](https://docs.gessocms.com/run/proxy/#serve-the-finished-folder), there is very little to attack there. In the [deployment that we recommend](https://docs.gessocms.com/run/internet/), the same Gesso that gives out the files also has the editor, the forms and the API. The web server in front answers for the editor at its own name only.
- The program of an add-on runs in a WASM sandbox, and does only what somebody with the right to change the settings allowed it.
- The editor and API get a strict Content-Security-Policy, CSRF tokens, rate limits, login lockout, upload validation and an audit log.
- Gesso contacts other servers only for what somebody set up or asked for, and [this is the list](https://docs.gessocms.com/run/security/#requests-to-other-servers). An address that somebody entered has to be public, so that nobody can use Gesso to reach into your network.
- Passwords are hashed with Argon2id. Two-step sign-in and passkeys are built in, and owners can require them.
- Saved passwords, API keys and signing secrets are encrypted. The key is not in backups, except in the two kinds that you ask for: `gesso backup --include-key` and a backup for another server.
- A site can require a second person to approve every change to the live site.
- Actions, base images and packages from npm and crates.io have fixed versions. Not fixed are the musl C compiler and library, which come from the packages of Debian and Ubuntu, the build systems of GitHub (`ubuntu-24.04`, `macos-15`, `windows-2025`) with the compilers in them, and BuildKit, which builds the image. The checks of a change, which build nothing that is published, run on the newest systems of GitHub and the newest Node 24. The files of a release come with SHA-256 checksums, a signature, attestations of where they were built, and a list of what is inside. [How to check them](docs/RELEASING.md#check-a-download-by-hand). There is no release yet.
