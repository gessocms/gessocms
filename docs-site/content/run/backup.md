+++
title = "Back up and restore"
description = "Make a copy of the whole site, keep it somewhere else, and practice getting it back."
weight = 30
[extra]
picture = "The screen Backups with the button Create and download"
caption = "A backup on the same server does not help when the server is gone."
group = "Every site"
+++

1. **Open Settings, then Backups, and choose Create and download**
   The file has the pages, posts, pictures, people and settings. You can go on working meanwhile.

<!-- picture -->

2. **Keep the file on another computer**
3. **Keep the key as well**
   It is `GESSO_SECRET`, or the file `secret.key` in the data folder. A backup leaves it out on purpose, because the file with the key is as good as your passwords. Without the key, saved passwords have to be entered again.

## Every night, by itself

You need not set up anything: in the night after a day with changes, Gesso makes a backup. They are in the same list under **Settings → Backups**, with the note *made by itself*.

- **When.** Shortly after 4 o'clock, on the clock of the site. If the computer is off then, five minutes after Gesso starts the next time. When nothing changed, there is no new one. Views alone are no change.
- **How many.** The last seven, and one for each of the four weeks before.
- **How much space.** Little on most computers: a picture is on the disk once, however many backups it is in. Only the database is copied each time. Together, with the pictures that only they still have, they take at most a tenth of the disk, but the last two always stay.
- **When the pictures are on another disk.** Then, and on a disk that cannot give a file two names, such as a memory stick, the pictures would have to be copied. Gesso does that only while all of them take less than 1 GB and a tenth of the disk. With a larger library, and always on Windows, where it cannot tell how much of the disk is free, **the pictures are not in these backups**. The list and the screen say so. Keep a copy of the folder `media` yourself. Such a backup brings back pages, posts, people and settings, and leaves the pictures as they are.
- **When the disk gets full.** The oldest go first, to leave room for your site. The newest never goes. When there is no room for a new one, **Home** says so, and Gesso tries again the next night. On Windows, Gesso does not know how full the disk is: there only the number of backups is limited, and a night without room is noticed when writing fails. It also says so when changes have been in no backup for a week.
- **Not wanted?** Switch off **Make a backup in the night after a day with changes** in **Settings → Backups**. Those that are there stay until you delete them. For a whole server, there is `GESSO_NO_NIGHTLY_BACKUPS=1`.

They are on the same disk as your site. If the disk breaks or the computer is lost, both are gone. So get one from the list now and then and keep it elsewhere, or let the scheduler do it as below. The key is not in them.

A picture that you delete stays in the backups that have it, until the last of them has gone. If many large files were deleted, the older backups go sooner, to keep to the limit.

## To another computer, with a scheduler

Whoever looks after a server can have a complete file every night as well. Then Gesso makes none of its own, unless something changed after that file.

1. **Let the scheduler of the server run this every night**

```sh
gesso backup --data-dir ./data --dir ./backups --keep 14
```

   Each file has its date in the name, such as `gesso-20261227-030000.tar.gz`, in UTC. When the new one is complete, the oldest go, so that 14 stay. A backup that fails or is stopped removes nothing. Files that this command did not write stay as well.

   With cron, that is this line. Name the whole path of the program, as cron does not look where you do:

```txt
0 3 * * * cd /srv/gesso && /usr/local/bin/gesso backup --data-dir ./data --dir ./backups --keep 14
```

   With Docker Compose, it is this command. The container can only write to `/data`, so the files are in `backups` there:

<!-- not run: needs the containers of deploy/docker-compose.yml; crates/gesso/tests/operations.rs runs what the container is asked to do -->
```sh
docker compose -f deploy/docker-compose.yml exec -T gesso /gesso backup --dir /data/backups --keep 14
```

2. **Copy the files to another computer**
   When the disk breaks, the backups beside the site are gone too. With Docker Compose, this puts them into the folder `backups` here first. It removes nothing there:

<!-- not run: needs the containers of deploy/docker-compose.yml -->
```sh
docker compose -f deploy/docker-compose.yml cp gesso:/data/backups ./
```

3. **Make sure that somebody hears of a night without a backup**
   Set `GESSO_BACKUP_MAX_AGE_HOURS=26`, with Docker Compose in `deploy/.env`. Your [monitor](@/run/monitor.md) then finds `backup` under `problems` when a change has been in no backup for longer. That works also when the scheduler itself has stopped, but the backups that Gesso makes by itself count too. To hear of the scheduler alone, switch those off: then the age of the last backup counts, whether something changed or not. The command says what went wrong and ends with an error, which most schedulers can report too. Neither knows whether your copy on the other computer worked.

## Get everything back

1. **Open Settings, then Backups, and choose Restore… beside a backup**
   **Restore from a file…** takes one from your computer. Gesso shows what is in it before anything changes.
2. **Choose Restore the whole site**
   Only an owner can do this, with their password or passkey. The whole site goes back: what was changed since the backup is gone from it, also what others did meanwhile. First Gesso makes a backup of the site as it is now, without the pictures if the one that you restore has none, as they stay. It is in the same list, so you can go back. If visitors wrote messages since the backup, the question says how many go. From then on nothing can be saved: whoever tries reads that a backup is being put in place, and everything that was saved before is in that backup.
3. **Sign in again**
   Gesso starts again, which can take some minutes on a large site. Until then nobody can work, and visitors may see an error for a moment. Everybody signs in with the password they had when the backup was made.

If something goes wrong on the way, or Gesso does not start with the backup, the site is as it was, and the screen says why.

### On a new, empty server

1. **Start Gesso with an empty data folder and open its address**
2. **Choose Move a site here or restore a backup, and pick the file**
   Gesso shows what is in it and asks for the key if the backup has none.
3. **Choose Move it here, and sign in**

It does not matter whether the old server still runs. If it does, read [Move to another server](@/run/move.md) first.

### On the server, with a command

This needs no browser and works also when Gesso does not start any more.

1. **Stop Gesso**
2. **Restore the file**
   Gesso checks it first, shows what is in it and asks. What was there moves to a folder with the date.

<!-- not run: the name of the file differs; crates/gesso/tests/operations.rs goes back like this -->
```sh
gesso restore --data-dir ./data ./backups/gesso-20261227-030000.tar.gz
```

3. **Start Gesso**
   Everybody signs in again.

With Docker Compose:

<!-- not run: needs the containers of deploy/docker-compose.yml -->
```sh
docker compose -f deploy/docker-compose.yml stop gesso
docker compose -f deploy/docker-compose.yml run --rm gesso restore --yes /data/backups/<file>
docker compose -f deploy/docker-compose.yml start gesso
```

## After a restore

People, roles, passwords and two-step sign-in go back to what they were when the backup was made. Someone you removed since then is a member again, and an old password works again, so check **Settings → People** after a restore. Every session, open invite, reset link, preview link and [connected AI app or key](@/write/claude.md) in the backup is [ended](@/run/what-ends.md), and everyone signs in again. What an app had suggested still waits for a person.

Passkeys, webhooks, publishing targets and saved keys are back as well: look through **Settings** for those you removed since. What was scheduled between the backup and now does not go live by itself, because somebody may have called it off. Whoever scheduled it is told. Later dates stay, so check the **Calendar** too.

Mails that were waiting in the backup are dropped, because most of them went out long ago. Webhook deliveries that were waiting are listed as failed with the reason "a backup was restored". If a receiver never got one, send it again from the list.

## For another system

Only Gesso reads a backup. For all pages, posts and pictures as Markdown and JSON, see [Take your content with you](@/run/take-along.md).

## If it went wrong

- **`already exists`** The command had `--out` with the name of a file that is there, and Gesso replaces no backup. Use `--dir` and `--keep` as above.
- **It says that Gesso is running.** Stop it first. Two programs never use one data folder.
- **`the backup is damaged or incomplete`** Nothing was changed. Copy the file from the other computer again. If that does not help, take the one before, or one from `backups` in the data folder.
- **`the disk that holds … is full`** There is no new backup, and nothing was changed. Meanwhile a backup needs room for a second copy of the database in the data folder, and for itself where it is written.
- **`the pictures of a nightly backup are kept in the folder files beside it`** Somebody copied one of these files from `backups` without the folder `files`. Choose **Download** in the list instead, which puts all of it into one file, or copy the whole folder `backups`.
- **It says that pictures are missing or damaged, and names them.** They belong to the backup, but are not on the disk any more, or not as they were. Everything else comes back. A backup that you download without them names them too, when you verify or restore it. Look for them in another backup.
- **You restored the wrong one.** In the browser: the backup that Gesso made just before is in the list. After a command: what was there is in `pre-restore-<date>` in the data folder.
- **The file is too large for the web server in front.** Raise its limit for `/api/editor/backups/restore/file`, or copy the file to the server and use the command.
- **It says that whoever runs this server has closed it to changes.** They used [`gesso switch`](@/run/close.md), and only they open it again.
- **Saved passwords do not work.** The key is missing or another one. See the table below.

## With or without the key

Mail passwords, webhook secrets and addresses, deploy credentials, AI keys, the client secret of the identity provider and two-step sign-in secrets are encrypted in the database with `GESSO_SECRET`, or with `secret.key` when that is unset. A backup leaves the key out, because an archive with both is as good as plain text. Keep a copy of the key in a password manager or a secret store.

| Restoring | What to do |
| --- | --- |
| On the same data directory | Nothing. The `secret.key` that is there stays. |
| On a new machine | Enter the key on the first screen when it asks. Or start with the same `GESSO_SECRET`, or put your copy of `secret.key` in the data directory before the first start. |
| Without the key | Content, people and settings work. Enter the saved passwords and API keys again. People with two-step sign-in use a recovery code, or a [reset](@/run/lost-access.md#good-to-know) that also turns it off. |

For a self-contained archive, for example one that goes straight into encrypted storage, run `gesso backup --include-key`. A backup made with **Create and download** never contains the key.

## What a backup holds

One site is one process and one data directory. Two sites are two processes with a data directory, a port and an address each; nothing is shared between them, so each can be moved, restored or deleted alone. Do not put a data directory on a network file system, and do not start a second process on it.

Everything durable is under the data directory (`./data` or `/data`):

| Path | Contents |
| --- | --- |
| `gesso.db` | SQLite (WAL mode, `synchronous=FULL`: what is saved is on the disk). |
| `secret.key` | The key that encrypts saved passwords and API keys, when `GESSO_SECRET` is not set. Mode `0600`. **Not in backups.** |
| `media/` | Content-addressed originals and variants. |
| `uploads/` | In-flight spool files. Usually empty at rest. |
| `imports/` | Uploaded exports until their import is done. **Not in backups.** |
| `backups/` | Archives created from **Settings → Backups**, those that Gesso makes at night (`…-nightly.tar.gz`, with their pictures in `files/`), those of `gesso backup --dir` if you name this folder, and database copies from before upgrades. |
| `public/` | The published site. Not in backups: Gesso builds it again from the database. Beside it `.public.gesso-cache`, what each page was made from (for a moment also with `-wal` and `-shm` at the end), and `.public.gesso-seen`, up to which change it was published. While a large change is under way there are also a folder `.public.gesso-new-…` and the mark `.public.gesso-unfinished`. |
| `pre-restore-<date>/` | What a restore replaced, in the browser or with the command. It takes as much room as the site did. Delete it once you are happy with the result. |
| `gesso.lock` | Held while Gesso runs. |

On Linux and macOS, Gesso gives the data directory mode `0700` and the database files `0600`. If another program reads the published files directly, such as Nginx with its own user, point `--public-dir` at a folder outside the data directory. Two servers cannot use one data directory: the second one stops and says so.

`gesso backup` (and **Settings → Backups → Create and download**) uses SQLite `VACUUM INTO`, so a live WAL database can be snapshotted without stopping the server. The archive is a `.tar.gz` of `gesso.db`, `media/`, and a SHA-256 manifest. While it works there are hidden files with `.gesso-` in their names, in the data folder and beside the archive. They go when it ends or is stopped. If it was killed, the next backup or the next start of Gesso removes them.

Stop Gesso before `gesso restore`; it refuses while a server is using the data directory. The browser does the same work: the server stops for it by itself and starts again. What happens:

1. Unpacks the archive next to your data and checks everything: checksums, paths, symlinks, and that the database opens. Nothing of yours has changed yet.
2. Shows what the backup contains and asks. Pass `--yes` in scripts. In the browser, a backup of the present state follows here.
3. Waits until everything that it unpacked is on the drive. Then it moves the current database and `media/` to `pre-restore-<date>/` and puts the backup in their place. It does not touch `backups/` or any other file.

If the computer loses power in the middle, the next start finishes the job. If a step fails, the finished steps are undone. When a server that restored from the browser does not start with the backup, it puts back what was there. The public site is rebuilt at the next start.

Restore also reads backups made with an older version; the database is upgraded at the next start. The editor can verify an archive without restoring it.

The database is not a substitute for the media folder. Rows without files are broken images.

A nightly backup is a small archive of the database and a list. The pictures are in `backups/files`, one of each. Where the file system can do that, they are hard links to those in `media/`, which take no space until the picture is deleted. Otherwise a small library is copied, and a large one is left out. To copy these backups with a tool such as `rsync`, take the whole folder `backups`, with `files` in it. When you move the whole data folder, `rsync -H` keeps the links. Without them the pictures are there twice until the next nightly backup, which links them again.

The editor keeps the newest 20 backups that people make there. `GESSO_BACKUPS_KEEP` changes that number. **Settings → Backups** lists these and those of the night, and `gesso backup --keep` counts only those made with `--dir`, so neither removes a file of the other. Those of the night are counted apart.
