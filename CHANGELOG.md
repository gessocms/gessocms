# Changelog

What changed for people who use Gesso. Versions follow the rules in
[docs/RELEASING.md](docs/RELEASING.md): before 1.0, a new middle number may
need you to do something, and then it says so here under **Before you update**.

Kinds of entries: Before you update, Added, Changed, Fixed, Security, Removed.
Security fixes say what is fixed and since when it was wrong. How to abuse it is
not part of this file.

## [Unreleased]

There is no release yet. This is what the first one will contain.

### Added

- A visual editor: click the page to change it, with layers, undo, named
  versions and a visual comparison.
- A version of how each hour of editing left a page or an item, for 90 days.
  Any two can be compared, and single blocks or fields put back.
- A page can be saved as a template for new pages. A template file takes pages
  with their pictures, forms and shared parts to another site, which shows what
  is in it before it adds them as drafts. `gallery/` collects such files.
- 48 ready-made sections, shared parts, and names for colors, sizes and styles
  that every page follows. A new site shows what is left to do before it goes
  online.
- Lists, quotes, tables, tabs, code, recordings, empty space, breadcrumbs, a
  table of contents and a search box as blocks. Maps, films and calendars of
  other websites can wait until a visitor asks for them.
- Twelve starters, among them a shop in the words of five trades, a restaurant,
  a club, an event and a handbook.
- Shared parts can have several looks, say what a page may change or leave out,
  and hold other shared parts.
- In Build: a menu for every block, several blocks at once, handles for spaces,
  columns and widths, copied looks, zoom, rulers, sums in fields, and a search
  for every action. All of it works with the keyboard; `?` shows the keys.
- Home and the bell list what waits for you, comments of guests included. The
  menu holds what your role can use.
- Every page says what visitors see and what is only in the draft. A page that
  went online can be put back.
- Content types with layouts, a page for each item, paged lists, feeds, saved
  views, and an item editor that saves while you type.
- With your own key, the AI drafts pages and posts, writes and changes texts,
  translates them, describes pictures and sums up a draft for its reviewer. You
  see the words as they come, can cancel, and see what you used. Everything is
  a suggestion or a draft. Without a key nothing in the editor mentions it.
- Import of pages from AI builders: their look on computers, tablets and
  phones, questions that open, tables, lists, icons and pictures behind
  sections. A page that is empty until a script writes it is refused with
  advice.
- Publishing as plain HTML, served by Gesso, downloaded as a zip, or sent to
  Cloudflare Pages, Cloudflare Workers, Netlify, S3 or a webhook. Only what changed is built again.
- Reviews, required approval, scheduled publishing, comments and mentions.
- A media library for pictures, documents, audio and video.
- Moving in from a WordPress export, spreadsheets and other files, with a plan
  to check first and a way to take it back.
- Forms, opt-in page views, webhooks, a REST and a GraphQL API for published
  content, and an AI tab that uses your own key and says what was wrong when
  an answer does not fit.
- Email and password accounts, two-step sign-in, passkeys, roles, an audit log,
  and signing in with an identity provider (OpenID Connect).
- AI apps such as Claude and ChatGPT can be connected, as far as the person who
  connects them may go. They read the site, suggest changes that a person
  keeps or discards, and publish what was kept when they are allowed to.
- What an app suggests waits on **Home**. One screen shows who asked, each page
  before and after, and every new address outside your site. You keep or discard
  it page by page or change by change, and each page says before whether it can
  go online. Looking at it asks no other computer for anything.
  The menu and the design are online as soon as you keep them, or wait for an
  approval where your site asks for one. What you kept can be taken back, and
  what you discarded can be brought back. Activity, the audit log and the
  history of a page lead back to it.
- Apps and the built-in AI can suggest every block and section, dark mode, block
  styles and the looks of shared parts, as far as the person may set them. The
  review names each of these changes and shows both sides in light and dark.
- The draft of a colleague is approved in a bar below its text, which stays open
  for corrections. **Approve and publish** is one step.
- Links to a draft for people without an account, who can comment if you want.
- `gesso backup` and `gesso restore`.
- A whole site moves to another server and back on the first screen, with its
  pictures, people, passwords and saved keys. Passkeys do not work at another
  address.
- **Forgot your password?** on the sign-in page, where the site can send mail.
  The answer does not say who has an account.
- Access for support: a named person comes in for a limited time, and what they
  look at and do is listed.
- **Close the site for a while**: nobody can change anything, or visitors see a
  notice. Also `gesso switch`.
- **Delete everything**, also as `gesso erase`, and a time after which the audit
  log forgets.
- For whoever runs a server: mail for all sites, `GET /healthz/details` for
  monitors, a storage limit, and how many backups stay.
- Cloudflare Workers take files over 25 MiB from R2.
- `gesso --demo`: a site anybody can try, which starts over every hour and
  contacts no other computer. AI apps, preview links and other ways in from
  outside are switched off in it. Each guest and each address has a share of
  the room, and nothing of it stays in the caches of others.
- Deploy files for Railway, Render, Fly, Coolify and CasaOS. None has been
  tried yet: see [deploy/README.md](deploy/README.md).
- Small servers with large sites: with 10,000 posts, Home, the bell, a preview
  and the check before publishing read what they show, not every post. One
  visitor with slow questions to the API does not hold up the others. An answer
  of the API is worked out once and given again until something changes. While a
  field with thousands of values is deleted, others can go on saving, and the
  audit log says how far it got.

- A logo in the header, in place of the site name.
- The editor in Portuguese (Brazil) and Spanish, chosen under **Account** for
  each browser. No native speaker has read these translations yet.
- **Your own details** in the settings: a phone number, opening hours or an
  address changes everywhere at once, also when the site is online.
- The panel before publishing names pages that still have the old number.
- Home names a page of your menu that is not online.
- Dark mode for visitors, as their device says or as they choose with a switch.
  Gesso works out the dark colors, and you can change each of them. The panel
  before publishing names text that is hard to read in the dark.
- Content types made from a template have the names of their fields in the
  language that you chose for the editor.
- **Block styles** for every kind of block, with where each is used.
- Names for shadows, widths, fonts, weights, line heights and gradients, and
  sizes of text that grow with the screen. Every name can have another one.
- **All settings** of a block: gradients, filters, layers, places that stay while
  scrolling, movement into view, and what changes while a button is pressed.

- The server says no instead of overwriting: a program that writes a whole item
  over text of others that is not published yet gets `409` with `look_first`,
  and one that publishes made-up details of a starter without naming them can
  get `409` with `example`. Read the draft again and send what you saw.

### Security

- Releases will be signed, with a list of everything that is inside the
  program. `install.sh` checks the checksum, and the signature when cosign is
  installed. It does not replace a newer Gesso with an older one.
- Only commits of `main` are released, and published files never change.

[Unreleased]: https://github.com/gessocms/gessocms/commits/main
