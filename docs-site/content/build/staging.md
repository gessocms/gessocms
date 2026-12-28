+++
title = "Try out changes first"
description = "Keep a second installation for trying things out, compare it with the one visitors see, and bring pages, design and menu over."
weight = 78
[extra]
group = "Programs"
+++

1. **Make a copy of the site in a second data folder**
   Make a backup of the real one and restore it into a new folder, here on your own computer:

<!-- not run: the backup of the real site is a file of yours; crates/gesso/tests/operations.rs restores one like this -->
```sh
gesso restore --yes --data-dir ./try ./gesso-20261227-030000.tar.gz
gesso --data-dir ./try --addr 127.0.0.1:4900
```

   Pages, parts and forms have the same ids in both then, which is how Gesso finds the page of one in the other. Leave the key of the real site out. Without it, the copy cannot send mail or publish to your host, because it cannot read those passwords.
2. **Make a key in each**
   Under **Settings → Connections → API keys**. The one where you try things out needs `content:read`, `media:read` and `site:read`. The real one needs `content:read`, `content:write`, `media:read` and `media:write`, for the menu also `content:publish`, and for the design also `site:design`.
3. **Compare**

<!-- not run: needs two sites; crates/gesso-server/src/promote/tests.rs runs this command against two -->
```sh
export GESSO_FROM_URL=http://127.0.0.1:4900
export GESSO_FROM_KEY=gso_…
export GESSO_TO_URL=https://www.example.com
export GESSO_TO_KEY=gso_…
gesso promote --check
```

   It lists what is different and changes nothing. It ends with 1 when something is.
4. **Bring it over**

<!-- not run: needs two sites; crates/gesso-server/src/promote/tests.rs runs this command against two -->
```sh
gesso promote pages/about menu
```

   It shows the differences again, the real site tries everything, and then the command asks. After that all of it waits in the calendar of the real site as one [release](@/write/releases.md). Look at it there and publish it. `--publish` does that at once.

## What goes along

| You write | What it is |
| --- | --- |
| nothing | Everything that is different. |
| `pages/about`, `pages/index` | One page, and the home page. |
| `pages`, `parts`, `layouts` | All pages, shared parts, or page templates of content types. |
| `menu` | The menu, in all languages. |
| `design` | Colors, fonts, names and styles, header, footer and icon. |

What a page cannot be without goes along when the other site does not have it: shared parts, forms, pictures and files. A shared part that is there already and says something else is only named, because other pages show it too. Take it along with `parts`.

Not taken along are posts and other items, which people write on the real site, people, settings, code for the head of every page and statistics. A form that is there already stays as it is. Content types come first, with [`gesso schema`](@/build/command-line.md#content-types).

| Option | What it does |
| --- | --- |
| `--check` | Only shows what is different. |
| `--yes` | Does not ask. Needed where nobody can answer, such as in a build. |
| `--publish` | Puts it online too, all of it or nothing. |
| `--drafts` | Takes the drafts, and not what is online on the first site. |

## Take it back

`gesso promote` ends with the line for that:

<!-- not run: the id is the one that gesso promote printed; crates/gesso-server/src/promote/tests.rs takes one back -->
```sh
gesso promote undo 01K…
```

Visitors and the drafts are as they were before, also when somebody published one of the pages by itself or deleted the release since. New pages go offline and to the trash, and forms stay, because somebody may have answered them. If somebody changed one of the pages since, or took it off the site, nothing is taken back, and you read which one it is. A key needs the right to publish for what is online. A site remembers its last 50.

## If it went wrong

- **“was changed here in the meantime”.** Somebody wrote on the real site while you compared. Run it again.
- **There is no content type “…” here.** Bring the content types first.
- **It has an older Gesso.** Update both to the same version.
- **Not online yet.** The site asks for [approval](@/run/approval.md), or a page has something in the way. The release waits in the calendar, and nothing of it is online.

## Good to know

Everything arrives in one step, or nothing. It is written with the rights of the person whose key it is, so somebody who may only change texts cannot bring another layout. A draft on the real site that is replaced goes into the history of its page as “Before a promotion”. **Activity** says who brought what, and from where.

The keys are never printed. The command reads them from the environment, where other programs on the computer do not see them.
