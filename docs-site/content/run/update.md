+++
title = "Update Gesso"
description = "Make a backup, change the program and start it. Gesso copies the database first, and you can go back."
weight = 31
[extra]
group = "Every site"
+++

1. **Make a [backup](@/run/backup.md)**
2. **Read the changes**
   [CHANGELOG.md](https://github.com/gessocms/gessocms/blob/main/CHANGELOG.md) says what is different and what you have to do.
3. **Get the new version and build it**

<!-- not run: fetches from GitHub and builds the whole program -->
```sh
git pull
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso
```

With Docker Compose:

<!-- not run: builds and starts containers -->
```sh
git pull
docker compose -f deploy/docker-compose.yml build
docker compose -f deploy/docker-compose.yml up -d
```

4. **Stop the old one and start the new one**
   Gesso copies the database to `backups`, brings it to the new version and builds the website again. Visitors see the old pages until the new ones are ready.
5. **Look at the site and at the editor**
   `gesso --version` says which one it is.

Gesso never looks for updates by itself, because it contacts nobody on its own. To hear of a new version, watch the repository on GitHub.

## Go back to the version before

1. **Stop Gesso and put the old program back**
2. **Restore the copy that was made at the update**
   The old version names the file when you start it.

<!-- not run: the name of the copy differs; crates/gesso/tests/operations.rs goes back like this -->
```sh
gesso restore --data-dir ./data ./data/backups/pre-upgrade-20260301-091500-schema25.db
```

What was written after the update is not in that copy.

## If it went wrong

- **`this data was last used by a newer Gesso`** You started an older version. Install the newer one again, or go back as above.
- **It does not start, because the copy cannot be written.** The disk is full. Nothing was changed.
- **A browser still shows the old editor.** Load the page again.

## Good to know

Before it changes an existing database, Gesso copies it to `backups/pre-upgrade-<date>-schema<N>.db` and keeps the last three copies. If the copy cannot be written, the upgrade does not start. A copy made before secrets were encrypted holds them as plain text, see [Secrets at rest](@/run/security.md#secrets-at-rest).

A copy like this replaces only the database. An older Gesso refuses to open a database that a newer one has upgraded, and says which copy to restore.

The public site in `public/` is built from the database. At startup, before it accepts visitors, Gesso brings that folder up to date when it is missing, incomplete, behind the database, or built by another version. The log says why. If that takes longer than 30 seconds, Gesso starts to answer and visitors get the previous build until the new one is ready.

`gesso publish` is not a migration. After content changes, export again and deploy the folder.
