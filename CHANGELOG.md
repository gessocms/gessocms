# Changelog

What changed for people who use Gesso. Versions follow the rules in
[docs/RELEASING.md](docs/RELEASING.md): before 1.0, a new middle number may
need you to do something, and then it says so here under **Before you update**.

Kinds of entries: Before you update, Added, Changed, Fixed, Security, Removed.
Security fixes say what is fixed and since when it was wrong. How to abuse it is
not part of this file.

## [Unreleased]

### Changed

- Faster for a head office with hundreds of websites: the question before a
  change is taken back, and the table of services. Opening a message is faster
  with tens of thousands of them.
- Lists of posts from the content API that are asked for the first time, several
  at once, come up to twice as fast on Linux.
- GraphQL makes ready only the fields that a query asks for. A list of titles
  comes more than twice as fast when the posts have long texts.
- A search in the list of a collection with thousands of long posts answers in
  a fifth of the time when few posts have the word, or none.
  A word that many have takes half the time in a list sorted by title, and where
  somebody chooses a related post.
- The tab with the published posts, and the box to link to a post, open at once
  in a collection with thousands of long posts. Both read all of them before.
- With thousands of long posts, finding a post to link to by its title takes a
  quarter of the time, a list sorted by title or another field too, and the
  reminders on the first screen come sooner. None of them reads whole posts now.
- On a site with thousands of translated posts, the editor draws a page, shows
  the menu of another language and starts a translation as fast as on one with a
  few. Each of them went through all translations of the site.
- The checks of a post or a page, and their previews, read only the translations of
  what is on it. With thousands of translated posts they come many times as fast.
  The same goes for the lists that the editor shows on a page.
- Where a shared part or a style is used comes up many times as fast with
  thousands of long posts, and so do the checks of a shared part. Before one is
  deleted, or a content type, Gesso no longer reads every post and every saved
  version.
- The content API answers 5 times as many questions for single posts on a site
  with 10,000 of them, as it keeps up to 64 MiB of answers and not 8. That memory
  is only taken while somebody asks for many different ones, and `--public-cache-mib`
  sets the limit. An answer that is worked out anew takes a fifth less work.
- A change of a product, an event or a project is online 2 to 6 times as fast when
  the site has hundreds or thousands of them and lists them by name, price, date of
  the event or in an order of your own. Only the pages that change are made again.
- In an archive of thousands of posts, an older post that goes offline or online, or
  gets another tag that many posts have, is online 2 to 8 times as fast.
- A site with `llms.txt`, an RSS feed of its pages, publish stats or a search file
  publishes a small change about as fast as one without. Before, each publish looked
  at the whole site: with 20,000 posts that took more than ten times as long. On a
  site with more than 2,000 pages these files follow a moment after the answer, like
  the sitemap. When a page goes offline, they are done before it.
- People whose role is limited to a collection get its export as CSV, its lists
  by title and the numbers on their dashboard as fast as everybody else. The
  export of 20,000 posts took them 3.3 seconds and now takes 0.35.
- Writing a long article no longer fills the database. Each save keeps the text
  before and after it, so that it can be undone, and up to 400 of them stayed for
  good. Of the saves of an item the latest 20 stay now, and older ones while they
  take less than 256 KB together. Pages, suggestions and **Versions** keep what
  they kept.
- Suggestions of an AI that change many posts open up to three times as fast, and
  so does keeping one of them: with 200 long posts 0.2 and 0.26 seconds instead of
  0.66 and 0.72. Every post of it read all edits of the whole suggestion again.
- Sites with an add-on whose program changes pages publish small changes as fast as
  others. Every publish looked at the whole site: 0.6 seconds with 20,000 posts, and
  now 0.06.
- Sites with documents, such as PDF files, publish small changes faster. Whenever a
  document came, went or got another name, and for nearly every change with more than
  90 of them, the whole site was looked at: 0.6 seconds with 20,000 posts, and now
  0.06.
- Sites that list other posts next to each post, with a filter that leaves out the
  post on this page, publish small changes faster. Every publish looked at the whole
  site: 0.7 seconds with 20,000 posts, and now 0.09.
- On sites with a few hundred pages up to 1,600, a change that is seen on nearly all
  of them is online sooner, such as a new post where each post lists the latest ones:
  with 1,000 posts 0.09 seconds instead of 0.4. The post and the pages with lists of
  posts come first, and the others follow within a second.

### Fixed

- A switch in the environment takes `1`, `yes` and `on` too, as in
  `GESSO_DEMO=1`. Only `true` was taken, and Gesso did not start with the others.
- On a Mac a page could be missing for one visitor at the moment the whole site
  was published anew. It took many visitors at once, and was rare.
- When the program of an add-on could not change a page, nobody was told. The screen
  **Add-ons** says what went wrong now.

## [0.1.0] - 2026-12-31

The first release.

### Before you update

- Only for sites made with the code of 21 December 2026 (commit `ed2ef9e`): the
  first start builds all published pages again, and some look different. What
  changes is listed in the
  [notes for upgrading](docs-site/content/run/update.md#from-the-first-public-version).

- For sites made before 27 December 2026: the pages of long lists are counted from
  the oldest item now, and "More to read" of the blog starter shows the posts next
  to each one. Those pages change once. Every address still answers. Why, and what
  stays, is in the
  [notes for upgrading](docs-site/content/run/update.md#pages-of-long-lists).
- For the same sites: links to a page that moved lead to its new address, and
  links on a translated page to translations that are online. Only pages with such
  links change, or all pages if one is in the menu. See the
  [notes for upgrading](docs-site/content/run/update.md#links-to-pages-that-moved-and-to-translations).
- `search.json` is only written if **Publish a search file** is on, under
  **Settings → Connections → Content API**. A search box used to bring
  it along, and has files of its own now. See the
  [notes for upgrading](docs-site/content/run/update.md#the-search-file).

- For sites made with code from before 0.1.0: text follows the text size that a reader
  set in the browser from the next change of the design on. No page changes by
  itself. See the
  [notes for upgrading](docs-site/content/run/update.md#text-that-follows-the-browser).
- Every site makes [backups by itself](docs-site/content/run/backup.md#every-night-by-itself)
  from now on, also one that exists already. If you have a scheduler for that, it
  goes on, and Gesso makes its own only when something changed after it. To have
  none, switch them off in **Settings → Backups**, or start with
  `GESSO_NO_NIGHTLY_BACKUPS=true`.

### Added

**Pages**

- A visual editor: click the page to change it, with layers, undo, named
  versions and a visual comparison. Every screen follows the text size that is
  set in the browser, and so do the pages that visitors read. Words that are selected in any text or heading become
  bold, italic or a link right there, also on a phone.
- 48 ready-made sections, and lists, quotes, tables, tabs, code, recordings,
  empty space, breadcrumbs, a table of contents and a search box as blocks.
  Maps, films and calendars of other websites can wait until a visitor asks for
  them.
- Thirteen starters, among them a shop in the words of five trades, a chain of
  shops, a restaurant, a club, an event and a handbook. A new site shows what is left to do before it
  goes online. Starters, ready-made sections and the pages that a new page can
  begin with are in English, Portuguese (Brazil) and Spanish, in the language
  chosen for the site.
- Shared parts, which can have several looks, say what a page may change or
  leave out, and hold other shared parts.
- A page can be saved as a template for new pages. A template file takes pages
  with their pictures, forms and shared parts to another site, which shows what
  is in it before it adds them as drafts. `gallery/` collects such files.
- A version of how each hour of editing left a page or an item, for 90 days.
  Any two can be compared, and single blocks or fields put back.
- In Build: a menu for every block, several blocks at once, handles for spaces,
  columns and widths, copied looks, zoom, rulers, sums in fields, and a search
  for every action. All of it works with the keyboard; `?` shows the keys.
- **All settings** of a block: gradients, filters, layers, places that stay while
  scrolling, movement into view, and what changes while a button is pressed.
- The search box for visitors finds every word on every page. A browser loads a
  short list and the few files that hold the words asked for, not the texts of
  the whole site. "Strasse" finds "Straße", and an Arabic word is found with and
  without its article.
- Every page tells chat apps and social networks its name, first text, address
  and first picture without being asked, and the front page tells search engines
  the address, phone number and hours from your own details. Pages that are
  online start with it once they are published again.
- Pictures in columns are loaded in the size of the column.
- New pages for **About**, **Contact**, **Prices**, **Gallery** and **Team** begin
  with ready-made sections, which have your phone number, address and opening
  hours in them if you gave them. If a page says other hours than yours, the
  check before publishing names both.
- The list and the layout of a new content type begin and end where the header
  does, in the text styles of the site.
- A media library for pictures, documents, audio and video. Photos of current
  phones with 24 or 48 megapixels are taken as JPEG, turned the right way and
  kept in a smaller size. HEIC becomes a JPEG in browsers that can read it, such
  as Safari, and others say what to do.

**Many locations**

- **Locations**, off by default: one website for a chain, with a page for each
  shop from one layout, a search by town or postcode, opening hours with
  exceptions, and texts that take in the values of each shop.
- One change for all shops, for a group or for a few, with a look at three real
  pages before, a begin and an end on the clock of each shop, a trial at a few
  first, and one click to take it back everywhere.
- Services that all shops offer, all except some, or only some. A shop asks head
  office before it switches one on or off.
- Parts of the layout that a shop may change, and places where it may add
  sections. Changes of the layout keep what shops wrote.
- All facts of all shops as a table, out to a spreadsheet and back. A table from
  another program works too: you see what each column is taken for and can change
  it.
- An import of a chain, from one export or from a website for each location,
  becomes locations with one layout, and asks about each difference before.
- **Brand network**, off by default: one head office, and a website for each
  location on any server. Head office shares pages, parts, content types and the
  look, and one change reaches all locations, all except some, or only some, at
  once or by the clock of each. It shows how far a change has come, and takes it
  back everywhere.
- Texts with values of each location, such as `{city}`. A missing one is named
  before anything goes out and is never shown to visitors.
- Services that all websites have, except some. Locations ask to switch them on
  or off, and add sections of their own in places that head office keeps.
- `gesso join` connects a new, empty website to its head office.
- `gesso import` shows what an export holds and imports it after a yes, on the
  server and without a browser.

**Design**

- Names for colors, sizes, shadows, widths, fonts, weights, line heights and
  gradients that every page follows, and sizes of text that grow with the
  screen. Every name can have another one.
- **Block styles** for every kind of block, with where each is used.
- Dark mode for visitors, as their device says or as they choose with a switch.
  Gesso works out the dark colors, and you can change each of them. The panel
  before publishing names text that is hard to read in the dark.
- A logo in the header, in place of the site name.

**Content**

- Content types with layouts, a page for each item, paged lists, feeds, saved
  views, and an item editor that saves while you type. Those made from a
  template have the names of their fields in the language that you chose for the
  editor.
- Articles can hold galleries, callouts, text that folds out and buttons, without
  JavaScript for visitors. The API takes them, and imports from WordPress, Ghost
  and Markdown keep them.
- A site can have several languages: pages, posts, shared parts, the menu and
  forms are translated beside their originals, with what is missing and what
  changed since. Each language has its own addresses, feeds, search file and
  sitemap, and languages written from right to left turn the design around, while
  phone numbers, mail addresses and the site name keep their order. The AI and AI
  apps can suggest the texts.
  A translation can go online before its original, and its menu leads to it then.
  **Start with the original** brings its pictures and buttons along, and whoever
  publishes a translation that lacks some of them is told which.
  **Publish all translated pages** takes them online together, and the first one
  brings the links to the other languages into the header, if you like.
- Several pages can be published, unpublished or moved to the trash at once, with
  **Choose several** in **Pages**. Each page keeps its own checks and reviews.
- **Your own details** in the settings: a phone number, opening hours or an
  address changes everywhere at once, also when the site is online. The panel
  before publishing names pages that still have the old number, and the settings
  offer to publish the pages where only that is new.
- Moving in from a WordPress export, spreadsheets and other files, with a plan
  to check first and a way to take it back.
  The title of a picture in Markdown becomes its caption, and a post of a blog
  with a later day waits for it.
  Pictures can lie beside the export of WordPress or Ghost in one zip. Links that
  name a page by its number, such as `/?page_id=17`, lead to it. The report names
  each Ghost card that was left out or became something else.
- Pages made with Gutenberg, Elementor, Divi, WPBakery and Bricks come in as
  sections and blocks. Custom fields, forms, redirects of three plugins, and the
  colors and fonts of the old theme come along. A WordPress site can also be read
  at its address, without its password.
- Several websites of one brand, or a WordPress network, become one site with
  locations. What is different at one of them is shown for a decision.
- After an import, each old page can be held beside the new one: lines that are
  missing, links, and how much a browser loads.
- Guides for people who come from Drupal, Squarespace, Wix, Contentful, Sanity,
  Strapi, Payload and Directus. A test runs what each of them shows, also over
  posts that nobody finished.
- Import of pages from AI builders: their look on computers, tablets and
  phones, questions that open, tables, lists, icons and pictures behind
  sections. A page that is empty until a script writes it is refused with
  advice.
- Forms, opt-in page views, webhooks, and a REST and a GraphQL API for published
  content. An answer of the API is worked out once and given again until
  something changes, and one visitor with slow questions does not hold up the
  others.
- Programs can read drafts, write and publish with a key, as far as the key and
  its person may: over the management API, with `gesso content`, `schema`,
  `media` and `types`, or with a client for TypeScript. A change that somebody
  else made meanwhile is not overwritten, and a request that is sent again does
  nothing twice.
- The content API finds items by a field of what they refer to, such as the
  posts of authors in one city, and by groups of filters of which one has to
  fit. REST, GraphQL and the TypeScript client can do it.
- Lists of the content API that are filtered by a field stay fast in long
  collections: the field gets an index once it is asked for often.
- The server says no instead of overwriting: a program that writes a whole item
  over text of others that is not published yet gets `409` with `look_first`,
  and one that publishes made-up details of a starter without naming them can
  get `409` with `example`. Read the draft again and send what you saw.
- Add-ons that other people made: blocks from a checked template, and small
  programs that do only what an owner allows. An owner installs them from a
  file. `gesso addon` makes such a file, and there is a guide with two examples.
- Docs for three kinds of readers: who writes, who runs a site, and who builds
  on it. Each page is about one thing to do, with a picture of the real editor.
  A test runs the commands and requests in them. Old addresses lead on. The
  search understands everyday words, and the pictures can be read on a phone.

**Going online**

- Publishing as plain HTML, served by Gesso, downloaded as a zip, or sent to
  Cloudflare Pages, Cloudflare Workers, Netlify, S3 or a webhook. Only what
  changed is built again. Cloudflare Workers take files over 25 MiB from R2.
- Whoever publishes on their own computer is shown two ways to visitors: sending
  the finished pages to a host, without a server, or Gesso on a server. Each says
  what it needs and what does not work with it.
- When many visitors come at once without a proxy in front, connections that
  have nothing to do make room for new ones.
- Every page says what visitors see and what is only in the draft. A page that
  went online can be put back. **View** opens the web address from the settings
  once it leads to the site, and the address of the editor until then.
- Reviews, required approval, scheduled publishing, comments and mentions. The
  draft of a colleague is approved in a bar below its text, which stays open for
  corrections. **Approve and publish** is one step. In a second round it shows
  what is new since your last look, below what you asked for, and whoever has the
  draft open sees each step at once.
- With approval on, whoever may edit can send changes without a draft for
  review, too: a change for many locations and who offers what, an end date, the order
  of a list, the menu and forms in other languages, your own details, the first
  **Put your site online** and taking an import back. The reviewer sees the same
  preview, asks for changes or approves, and an approval counts only for what they
  saw.
- Reviewers and a day can be chosen for a review, and a draft can be compared
  with what was approved last. Whoever may comment can suggest another text for
  a block or a field.
- A planned draft that somebody goes on writing says that the plan is older.
  **Use this version at the planned time** takes the new text along, and the
  notice on Home names what was written later and is not online.
- Releases: drafts, a new look, redirects and pages that go offline, with one
  review, one day, one button to publish and one way back. Posts that are ticked
  in their list go in together.
- A new post begins with the author who has the name of the account, and the
  calendar shows what went online and by when a review is wanted.
- A day on which a page or an item goes offline by itself, also for one that is
  online and has nothing to publish. The calendar moves
  what is planned to another day, by dragging or with the keyboard, and shows
  releases, end dates, reviews that are due and drafts that are approved.
- Two people write in one article or in one text of a page: their paragraphs are
  put together, and it says who is writing where. When both changed the same
  paragraph, one of them chooses, and the other version stays in the history.
  Whoever was not chosen hears of it at once and can bring theirs back, and then
  the other one hears of that.
- Changes and comments of others appear at once, on one connection for each tab
  that ends when nobody looks at the tab.
- Preview links also lead to a website that you built yourself, once you say
  where its preview page is. `GET /api/v1/preview` gives it the draft in the shape
  of what is published, for as long as the link works.
- For an agency with several clients: `deploy/new-site.sh` prepares one more
  installation on a server, with its own port, key and names. **Other sites**
  under **Settings**, then **Connections**, lists other installations with their
  version, last publish, last backup and waiting reviews. People on the list can
  sign in there with their account here, once an owner turns that on. See
  [The sites of several clients](docs-site/content/run/agency.md).
- `GET /status` of the write API says the version, when something was published
  and backed up last, and how many drafts wait for a review.
- Code from other services, such as a newsletter form, comments or a checkout. Off
  until an owner lets something in by name, with the hosts it may reach. It stands
  in a frame that cannot read or change the page. Only an owner sees the code and
  changes it.
- `gesso promote` compares two installations, says what is different, and brings
  pages, parts, the menu and the design from one to the other after a yes: all of
  it or nothing, as a release, with `gesso promote undo` as the way back. A key
  needs the new scope `site:design` to bring a design.
- Links to a draft for people without an account, who can comment if you want
  and point at the place they write about. One link to the whole site lists
  every draft that there is to look at.
- Home and the bell list what waits for you, comments of guests included, and
  name a page of your menu that is not online. The menu holds what your role
  can use.

**AI**

- With your own key, the AI drafts pages and posts, writes and changes texts,
  translates them, describes pictures and sums up a draft for its reviewer. You
  see the words as they come, can cancel, and see what you used. When an answer
  does not fit, it says what was wrong. Without a key nothing in the editor
  mentions it. An owner can share one key with chosen roles, with a monthly limit
  for each person and for all.
- AI apps such as Claude and ChatGPT can be connected, as far as the person who
  connects them may go. They read the site, suggest changes, and publish what
  was kept when they are allowed to. The first day of a page is always the
  decision of a person.
- Everything from an AI is a suggestion or a draft: a person keeps or discards
  it. What an app suggests waits on **Home**. One screen shows who asked, each
  page before and after, in light and dark, and every new address outside your
  site, and says before whether a page can go online. Looking at it asks no
  other computer for anything. The menu and the design are online as soon as you
  keep them, or wait for an approval where your site asks for one. What you kept
  can be taken back, and what you discarded can be brought back. Activity, the
  audit log and the history of a page lead back to it.
- Apps and the built-in AI can suggest every block and section, dark mode, block
  styles and the looks of shared parts, as far as the person may set them.

**People**

- Email and password accounts, two-step sign-in, passkeys, roles, an audit log,
  and signing in with an identity provider (OpenID Connect).
- Roles of your own: an owner chooses the permissions, and whether a role counts
  on the whole site or for some pages, content types and items only. The manager
  of a branch then writes and publishes that branch and nothing else. Groups of
  the identity provider can give these roles too.
- An owner can let an editor read form messages. For everybody else **Messages**
  is not in the menu.
- **Forgot your password?** on the sign-in page, where the site can send mail.
  The answer does not say who has an account.
- An invitation can say whom it is for, so that several open ones can be told
  apart. Only the team reads it.
- Access for support: a named person comes in for a limited time, and what they
  look at and do is listed.
- The editor in Portuguese (Brazil) and Spanish. It opens in the language of the
  browser, and **Account** changes that for each browser.

**Running it**

- A guide for a Linux server without Docker, with a systemd unit, and a
  list of browsers.
- The editor opens in few round trips, and the browser keeps every one of its
  files until it changes.
- **Backups by themselves**: in the night after a day with changes, without any
  setting. The last seven stay and one for each of four weeks before, the pictures
  are on the disk only once, and the oldest make room when the disk gets full.
  A large library on another disk is not copied: then the pictures are not in
  these backups, and the screen says so.
  **Home** says so when there is no new one. They are on the same disk as the
  site, so keep a copy elsewhere as well.
- `gesso backup` and `gesso restore`. For every night on a server there is
  `gesso backup --dir … --keep …`: files with a date, of which the newest stay.
- All content in one ZIP for other systems: every page and item as Markdown and
  as JSON, with the pictures and files. In **Settings → Backups**, and as
  `gesso export`.
- A whole site also moves to another server
  and back on the first screen, with its pictures, people, passwords and saved
  keys. Passkeys do not work at another address, and AI apps are connected
  again.
- **Restore a backup from the browser**: owners choose one of the list or a file under
  **Settings → Backups** and see what is in it. Gesso makes a backup of the present
  state first, which has everything that was saved until then, and puts everything
  back if it does not start with the old one. The question says how many messages
  of visitors go. A
  new, empty server takes a backup on its first screen.
- **Close the site for a while**: nobody can change anything, or visitors see a
  notice. Also `gesso switch`.
- **Delete everything**, also as `gesso erase`, and a time after which the audit
  log forgets.
- For whoever runs a server: mail for all sites, `GET /healthz/details` for
  monitors, a storage limit, and how many backups stay.
- Large sites publish at once: a new post, a correction and taking a page offline
  are online in well under a second with 20,000 posts, and change about ten files.
  Of a change that every page shows, visitors get the front page and the newest
  posts first, and somebody else's change goes before the rest. When that fails
  half way, Gesso tries again by itself and says that only some pages are new.
- With a full disk visitors keep the published site, also after a restart, and
  the editor comes back once there is space.
- Lists on the page of an item can show the items next to it.
- A post is online, corrected or offline in about the same time however many posts
  there are, because a publish reads and writes only the pages that show it. After
  a restart visitors get the site at once, and Gesso compares the files
  afterwards. What ended while the server was off is taken offline first.
- Small servers with large sites: with 10,000 posts, Home, the bell, a preview
  and the check before publishing read what they show, not every post. While a
  field with thousands of values is deleted, others can go on saving, and the
  audit log says how far it got.
- Deploy files for Railway, Render, Fly, Coolify and CasaOS. None has been
  tried yet: see [deploy/README.md](deploy/README.md).
- For a server of your own, `deploy/make-env.sh` writes the address and the
  secrets into `deploy/.env` once, and shows the key to save. The docs say how
  much memory building needs, `LEAN_BUILD=1` needs less, and an image can be
  built on one computer and sent to another.
- `gesso --demo`: whoever opens it gets a copy of a flower shop for themselves,
  without an account, and lands on its prices. A copy is deleted after an hour
  or when nobody uses it. The demo contacts no other computer and takes nothing
  in: no forms, imports, AI apps, preview links or other ways in from outside.
  Copies, memory, disk and what one address may use have a limit.

### Changed

For sites made with the code from before this version, most of all large ones:

- On a site with many pages, a selected button or link says at once where it leads.
  The editor used to load the list of all pages each time. With 200 pages or more,
  **Find a page…** below **Leads to** opens a search, instead of a list of all of them.
- An AI app reads and edits posts of a large blog as fast as those of a small one,
  and people who save in the meantime no longer wait for seconds.
- Long lists: with 20,000 posts, the list opens, scrolls and sorts by last edit,
  by address or by hand about ten times faster. A search for a word that many posts
  have takes half the time, one for a rare word as long as before.
  Saving all of them as a CSV file, and reading all of them through the write API,
  takes about an eighth of the time. The more posts, the larger the difference.
  Sorting by title or date, and the tabs, take as long as before.
- A list that is searched, narrowed with a tab, or sorted by title or date is saved as
  a CSV file many times faster if it is long: Gesso puts it in order once instead of
  once for each 200 rows. The file has the list as it was when the export began,
  so what somebody edits meanwhile is neither left out nor in it twice.
- **Statistics → Google** opens faster on a site with many pages: the server looks for
  titles and addresses to mend. With more than 200 pages, **Inspect page** is a search
  instead of a list of all of them.
- A program that reads all redirects of a large site through the write API is done
  in a fraction of the time.
- On a large site with several languages, the public API answers the first question
  for posts of the main language after a save faster.
- The picture before a film (**Video** block) is sent in a size for pages, up to
  1600 pixels wide, and no longer as the file that was uploaded. A photo of 4000
  pixels took 9 to 20 times fewer bytes in our test. Pages with such a film change
  once at the update.
- Pages name a small copy of the picture for the browser tab, if the chosen one is
  a JPEG, PNG, WebP or still GIF of 960 pixels or more and the copy is the smaller
  file. Every page of such a site changes once at the update.
- After somebody changed the description or the name of a file in the library, the
  next publish of a post is as fast as any other, and a new description of a picture
  is online sooner. On a large site both waited for a look at every page. Some
  changes still do: a picture in the header, the footer or a template, the logo or
  the icon, one in more than 64 items or on more than 160 pages, and any change on a
  site with locations. So does the first publish after the update.
- On a large site, publishing takes a third of the work or less when one of the newer posts
  with an old address goes offline or into the trash, comes back or gets another address.
  Every post from an import has an old address, and each time Gesso looked at the whole site.
- A backup with a large library is checked and put in place much faster, with
  `gesso restore`, in **Settings → Backups** and when a site moves to a new server:
  Gesso no longer waits for the drive after every single file. As until now,
  nothing of the old site is touched before everything is on the drive. This
  helps on macOS, and on Linux (5.8 or newer) with ext4, XFS or Btrfs. Elsewhere,
  as on Windows, only checking a backup is faster.
- A post opened from a long list knows sooner which are the previous and the next
  one. With 20,000 posts by last edit, by address or by hand, that takes about a
  twentieth of the work near the top of the list and a quarter at its end. By title
  it is an eighth. A search and the tabs gain less.
- The translation of a long page opens without a standstill. A page with hundreds of
  formatted texts used to stop the browser for seconds.
- Page views that come at the same moment are stored together. A site that counts
  its visits takes many more of them at once, and saving waits less beside them.
- While thousands of webhook deliveries wait, such as for a receiver that is down
  or a webhook that is paused, sending the next one costs the server far less work.
- Writing in a long article uses less of the connection: the answer to each save no
  longer repeats the text. For one word in an article of 50 KB the server used to
  send 50 KB back, and 100 KB once the article was published.
- After a crash, or when posts were due while Gesso was off, a large site answers
  visitors sooner. What changed is online before the first answer as before, but
  the look at every file of the site follows after it. That holds for up to 64
  changed posts. Visitors still wait for that look after a restore, after a publish
  that was cut off, after a change of the menu or the design, when a post with old
  addresses went offline, and on a site with locations. The same goes for a site with
  several languages when a post comes to a long list, such as that of its author. A
  file that somebody changed in or added to the folder of the published site while
  Gesso was off is put right by the look, so visitors can get it until then.
- An automatic deploy to a bucket, Cloudflare or Netlify starts sooner on a large site,
  and takes far less work on the server: it reads only files that changed since the
  last one, and no longer copies the site first. **Deploy now** still reads all of
  them. On Windows every deploy does.
- Posts that end at the same moment go offline together, with one publish instead
  of one for each.
- An upload to the library is answered as soon as the file is stored. On a large site
  it used to wait until Gesso had read every text that is online, to see whether a
  page shows a file that was deleted before. That happens afterwards now, once for
  all files that arrive in the meantime.
- The button in the header can call a telephone number, with `tel:` in front of it.
- **Design → Menu and footer** says sooner which links lead to a draft or to
  nothing on a site with many posts. It asks only about those links, and no longer
  for every address of the site.
- Putting an item first in the order by hand, or moving it a few places, no longer
  keeps everybody else from saving on a large site. With 20,000 posts, all of them
  got a new number each time. The `position` in the write API and in a takeout still
  says what comes first, but it is no longer 1, 2, 3 and so on after a move: numbers
  are left out, and they can be below zero. In a brand network, head office now has to
  send only the entries whose number changed, mostly the one it moved. At a location
  with entries of its own, one that head office put last can come after those. An entry
  of head office that a location moved before this update goes back to its place the
  next time that head office sends an entry.
- A very long page scrolls faster in the editor. On a page with 400 dishes, each step took
  about a tenth of the time on the screen of a phone, and about a sixth on that of a
  computer. A page with 100 dishes needs less than half, and a short one as long as before.
- The public API keeps its ready answers while somebody writes or visitors are counted.
  Before, every saved draft and every stored page view made it work out all of them
  again. After something public changed, it still does.
- In the library, **Used in** and **Unused only** answer at once on a site with many
  posts, and deleting a file no longer keeps others from saving while Gesso looks for
  places that still use it. After the update Gesso reads all texts of the site once, in
  the background. Until that is done, these answers take as long as before.
- A site with a search box publishes a post as fast as one without. Before, each publish
  looked at the whole site. Now only the search files that have the post are made again.
- On a large site with several languages, publishing a post or its translation is much
  faster. Before, each publish looked at the whole site. Some still do, such as a shared
  part or a design that gets a translation, or a post when the pages of its author and
  its tags have more than 16 pages of lists together.

### Fixed

The same, for sites made with the code from before this version:

- The search for a page to link to looks through all pages. On a site with more than
  1,000, those further back could not be found.
- **Statistics** opens quickly on a site with many posts or many visits, and also
  answers with a million stored page views. It gave up after 30 seconds before.
- Home lists your open drafts again after more than 200 newer things of yours
  went online, for example with an import. What somebody else changes in
  something you made is no longer listed as your draft while it is online.
- Home takes longer with more open drafts on the site, and no longer with
  everything that was ever made there. Large sites where most is online notice it.
- A picture in rich text whose address names a small copy, such as from pasted HTML,
  always comes with all its sizes. Before, that depended on whether something else on
  the site had the same picture.
- A site that counts its visits stores a page view without reading through all
  posts. On a site with many posts, visitors and whoever saves waited for that.
- A server sends two to three times as many pages a second as before, with half of
  the processor time for each. With few visitors nobody notices: a page was
  already there in about a millisecond. On more than two cores, more threads
  (`TOKIO_WORKER_THREADS`) help now.
- A file that does not belong to the published site, or was changed by hand there, is
  put right also when somebody publishes while Gesso is still making the pages of a
  large change. Before, it could stay online until the next look, such as a page that
  is offline.
- A page or a layout with a list opens and follows your changes faster in the
  editor when the content type has many entries. The canvas read all of them
  each time, and now it reads those it shows.
- A picture that is deleted from the library while somebody publishes is gone from the
  pages, too. In a rare moment a page kept an empty frame in its place until the next
  look at the whole site.
- A post that was taken offline could stay in the list of an author or a tag. This
  happened when several people published within the same moment, on a site with
  enough posts for many list pages. The next look at the whole site put it right.
- When the server goes down right after somebody changed a collection or its fields,
  the first visitors after the next start get the site with that change. Before, they
  got the old pages until Gesso had looked at the whole site.
- At a location of a brand network, the entries of a **Fixed** content type keep the
  order that head office gave them, and visitors see them as head office last sent
  them. A location still puts its own entries where it wants them.
- When you keep a suggestion of an AI app for the design, you get all of it. A new
  button in the header could not be kept at all, and of several colors some stayed as
  they were, because Gesso took its own first step for a change by somebody else.
- An AI app that adds a map writes the street and town, or any link to a place in
  Google Maps. An address that cannot be shown is refused. Before, it was taken and
  the published page had nothing in its place.

### Security

- What visitors send with a form is shown only to people who may read messages, in
  the log of webhooks too, and only they can have it sent to another place.
- An owner can let Gesso look for a new version once a day. It is off until then,
  asks only GitHub for the list of releases, and says nothing about the site. Home
  and `/healthz/details` then say when a version fixes a security problem.
- Every crate forbids `unsafe` code, the one that reads uploaded pictures too, and
  a test looks at each. The page about security names every request that Gesso
  sends to another server.
- Releases are signed, with a list of everything that is inside the
  program. `install.sh` checks the checksum, and the signature when cosign is
  installed. It does not replace a newer Gesso with an older one.
- Only commits of `main` are released, and published files never change.

[Unreleased]: https://github.com/gessocms/gessocms/compare/v0.1.0...main
[0.1.0]: https://github.com/gessocms/gessocms/releases/tag/v0.1.0
