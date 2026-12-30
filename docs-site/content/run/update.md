+++
title = "Update Gesso"
description = "Make a backup, change the program and start it. Gesso copies the database first, and you can go back."
weight = 31
[extra]
group = "Every site"
+++

1. **Make a [backup](@/run/backup.md)**
2. **Read the changes**
   [CHANGELOG.md](https://github.com/gessocms/gessocms/blob/main/CHANGELOG.md) says what is different and what you have to do. Your site is from 21 December 2026 or older? Then [pages look a little different](#from-the-first-public-version) afterwards.
3. **Get the new version**
   The way you got the old one. With the installer:

<!-- not run: downloads from GitHub -->
```sh
curl -fsSL https://gessocms.com/install.sh | sh
```

With Docker Compose:

<!-- not run: downloads the image and starts containers -->
```sh
git pull
docker pull ghcr.io/gessocms/gessocms:latest
docker tag ghcr.io/gessocms/gessocms:latest gesso:latest
docker compose -f deploy/docker-compose.yml up -d
```

From the source:

<!-- not run: fetches from GitHub and builds the whole program -->
```sh
git pull
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso
```

   On Windows, download the new program and put it in the place of the old one.
   `deploy/.env` with your secrets stays as it is. Do not make a new one: a new `GESSO_SECRET` cannot read the passwords and keys that are stored.
   Building from the source needs as much memory as the first time: see [What building needs](@/run/install.md#what-building-needs). Did you build the image on another computer? Then [do that again](@/run/internet.md#a-small-server).

4. **Stop the old one and start the new one**
   Gesso copies the database to `backups`, brings it to the new version and builds the website again. Visitors see the old pages until the new ones are ready.
5. **Look at the site and at the editor**
   `gesso --version` says which one it is.

## Hear of a new version

Security fixes come only in the newest version, so somebody has to know when there is one. Choose one of these:

- **Let Gesso look.** Open **Settings**, then **Backups**, and switch on **Look for a new version once a day**. Only an owner can do that, and it is off until then. When there is a newer version, a note stands on **Home** for people who may change the settings, and it says whether the version fixes a security problem. `/healthz/details` reports such a fix as well, see [What the answer says](@/run/monitor.md#what-the-answer-says).
- **Use a feed reader.** The address is `https://github.com/gessocms/gessocms/releases.atom`. It is the same list.
- **Let GitHub write to you.** Choose **Watch** on the [repository](https://github.com/gessocms/gessocms), then **Custom**, **Releases** and **Security alerts**. That needs an account there.

With the check on, the server asks this one address once a day, and once when you switch it on. GitHub sees the internet address of your server, as with every request. The request does not say which site it is or which version you have. Gesso reads only the numbers of the versions and whether their notes have a part named **Security**. It loads and installs nothing, and it takes no text and no link from the answer. If GitHub does not answer, it asks again the next day.

## Go back to the version before

1. **Stop Gesso, and leave the program as it is**
   The version that you have now can read every copy. The old one may not.
2. **Restore the copy that was made at the update**
   It is in the folder `backups` of the data folder. The name has the date and time of the update, in UTC. Take the newest one that starts with `pre-upgrade-`.

<!-- not run: the name of the copy differs; crates/gesso/tests/operations.rs goes back like this -->
```sh
gesso restore --data-dir ./data ./data/backups/pre-upgrade-20260301-091500-schema25.db
```

3. **Put the old program back and start it**

What was written after the update is not in that copy. Everybody signs in again, and open invites have ended.

## If it went wrong

- **`this data was last used by a newer Gesso`** You started an older version. Install the newer one again, or go back as above. The message names the copy.
- **`Migrate(VersionMissing(26))`** That is the same in the [first public version](#from-the-first-public-version). It names no copy and cannot read one either: `gesso restore` says `archive: invalid gzip header` there. Your data is as it was. Put the newer program back and go back as above.
- **It does not start, because the copy cannot be written.** The disk is full. Nothing was changed.
- **A browser still shows the old editor.** Load the page again.

## Good to know

Before it changes an existing database, Gesso copies it to `backups/pre-upgrade-<date>-schema<N>.db` and keeps the last three copies. If the copy cannot be written, the upgrade does not start. A copy made before secrets were encrypted holds them as plain text, see [Secrets at rest](@/run/security.md#secrets-at-rest).

A copy like this replaces only the database. An older Gesso refuses to open a database that a newer one has upgraded. All but the first public version say which copy to restore.

The public site in `public/` is built from the database. At startup, before it accepts visitors, Gesso brings that folder up to date when it is missing, incomplete or behind the database. The log says why. A few posts that were due while Gesso was off, or saved just before it went down, take a moment, also on a large site. After a restore, a publish that was cut off or a change of the design, and on a site with a search box, several languages or locations, it compares every file first, which can take some seconds. If that takes longer than 30 seconds, Gesso starts to answer and visitors get the previous build until the new one is ready.

In all other cases it answers first and compares every file then. Until that is done, visitors get the pages that an older version made, and files that somebody changed in that folder or added to it by hand.

`gesso publish` is not a migration. After content changes, export again and deploy the folder.

In a site made with code from before 0.1.0, a request to delete a field or an item that waits during the update has to be sent again.

## Pages of long lists

A site made before 27 December 2026 changes once in two places, so that a new post no longer changes thousands of files:

- **Lists that are split over several pages**, with the newest first. The first page still has the newest items. Behind it, the pages are now counted from the oldest item: `/blog/page/2/` has the oldest ones, and the highest number comes right after the first page. A post stays on its page when newer ones are added. Before, each new post pushed every other one down, and all pages changed. Every address that answered before still answers, with other posts on it. The links between the pages say **Newest** and **Oldest** at the ends.
- **"More to read" in the blog starter** shows the two posts that went live before the one a visitor reads. It used to show the two newest posts, so each new post changed the page of every other. Gesso converts the list if it is as the starter made it. A list that you made or changed stays as it is. To have the same there, choose **Only the items next to the one on this page** in [its settings](@/build/layouts.md#show-a-list-on-a-page).

The next deploy to another host sends these pages once. Lists in another order, lists with a limit, and lists whose entries show their number keep their pages.

Gesso also no longer keeps a second copy of the site in `.public.gesso-spare`. It removes that folder after the first start.

## Links to pages that moved, and to translations

On a site made before 27 December 2026 the first start also corrects links. That changes these pages once:

- **A page that links to the old address of another page** links to its new address. Before, visitors were sent on from the old one.
- **A translated page that links to the original of another page** links to its translation, if that is online.

- **Every page, if the menu or the button in the header leads to the old address of a page.** They lead to the new one, and in every language the page is in the menu again.

A site where no page moved keeps its pages, but for the translated ones with such links. If you pointed a link on a translated page at the original on purpose, it leads to the translation now.

## What pages tell about themselves

On a site made before 28 December 2026 nothing changes by itself. Each page, post or item gets these when somebody publishes it again:

- **Its name, first text, address and first picture for chat apps and social networks**, where you left the fields under **Google and sharing** empty. If a page should not share its first picture, [choose another one](@/write/google.md) first.
- **On the front page, the address, phone number and opening hours for search engines**, from [your own details](@/write/details.md).
- **Smaller pictures in columns.** Browsers load the size that fits the column. Before, they loaded one as wide as the window.
- **Phone numbers, mail addresses and the name of the site in their own order** on pages that are read from right to left.
- **No summary above a post that only repeats its beginning.** Imports made such summaries for posts that had none. Lists still show them.

## The picture in the browser tab

On a site made with 0.1.0 or older, every page changes once at the update if it can name [a smaller copy](@/build/design.md#colors-fonts-and-styles-with-a-name) of the picture for the tab. That is so for most pictures that are 960 pixels wide or more. The next deploy to another host sends these pages once. The picture stays at its address, so a page that a browser or a proxy still keeps from before goes on to work.

## Text that follows the browser

People who need larger letters can set that in their browser. On a new site all text follows: sizes, starters and ready-made sections are measured from the size that the reader chose. Whoever did not choose one sees the same pages as before.

On a site made with code from before 0.1.0 no page changes by itself:

- **The sizes of the site** follow from the next change under **Design → Colors and fonts** on. A size that you typed yourself in pixels stays as it is until you set it again there.
- **A block with a size of its own** keeps it. Type the size again, or choose one of the names of the site, such as **Large**.

## The picture before a film

On a site made with 0.1.0 or older, a page with a film that has a picture changes once at the update. For a large photo it names a smaller version, which visitors load much faster. The files stay at their addresses, so a page that a browser or a proxy still keeps from before goes on to work.

## The search file

The [search box](@/write/blocks.md) finds every word now and has files of its own. `search.json` is only written if **Settings → Connections → Content API → Publish a search file** is on. If a program of yours reads that file and the setting was off, because a search box brought the file along, turn the setting on.

**Every page with a search box changes once.** The script of the box has a new address. The box finds "Straße" for "Strasse" and the other way round, long words with places to break, and Arabic words with and without their article.

## From the first public version

This is for sites made with the code of 21 December 2026 (commit `ed2ef9e`). The first start builds every published page again, and the HTML differs from before. Sites from later code keep their files byte for byte, but for pages with [a picture before a film](#the-picture-before-a-film), pages that name [a smaller picture for the browser tab](#the-picture-in-the-browser-tab), [the pages of long lists](#pages-of-long-lists), pages with a [search box](#the-search-file) and [links to pages that moved](#links-to-pages-that-moved-and-to-translations).

What a visitor can see:

- Text blocks with formatting have a line height of 1.65, underlined links, a bar beside quotes, a box around code, and headings of their own sizes. Look at pages that have long texts first.
- With the extension for a table of contents, the table stands inside the page after its first heading and can be folded. The reading time stands there too.
- A film or map keeps the size that you gave it.
- A picture beside other blocks in a row keeps its shape. If you gave it a width in percent, it now takes that share of the row, and if you set how it grows or shrinks, that counts now. Such a picture can be smaller or larger than before.
- The page for addresses that do not exist has a new look.

What only programs see:

- The content of a page is inside `<main id="site-content">`, with a link to it that shows when somebody uses the keyboard. Empty paragraphs are left out. Styles have a fixed order, and long words break instead of making a phone scroll sideways.
- A picture can also be offered as WebP in its full size, and pages have packed copies (`.br`, `.gz`) next to them.
- If the counting of page views was on, every page now loads the script for it by itself. Take out the script tag that you had to add by hand, or each view is counted twice.
- As long as a site has only the placeholder as its address, it has no canonical links and no sitemap. Set the address under [**Settings → Site**](@/run/site-settings.md#web-address-and-language).
- Feeds and structured data name the language, films of YouTube and Vimeo are told the address of your site, which their players ask for, and a `_headers` file is written. The word counts in `analytics.json` can differ slightly.

Before the upgrade, keep a copy of `public/`. Afterwards, compare your most important pages with it.
