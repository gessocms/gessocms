# Roadmap

What Gesso does today, what is being worked on, what is planned, and what is not.
There are no dates here, because they would only be guesses. What changed in each version
is in the [changelog](../CHANGELOG.md). The website has
[the same, shorter](https://gessocms.com/roadmap), in three languages. Whoever changes one
changes the other (`website/src/words/pages/roadmap.mjs`).

## What Gesso does today

**Pages**

- A visual editor: click the page to change it, on a computer or a phone, with layers, undo, and a history with the changes marked and a way back.
- Ready-made sections, shared parts, block styles, a dark mode for visitors, and thirteen starters: `local-business`, `chain`, `restaurant`, `club`, `event`, `north-studio`, `product-launch`, `blog`, `journal`, `portfolio`, `handbook`, `changelog`, `blank`.
- A media library that makes small versions of pictures and knows where each one is used.

**Content**

- Content types with a page for each item, paged lists, feeds, saved views for long lists, and an item editor that saves while you type.
- Several languages: pages, posts, the menu and forms are translated beside their originals. The editor is in English, Portuguese (Brazil) and Spanish.
- Moving in from WordPress, Ghost, Webflow, Hugo and other Markdown sites, HTML, spreadsheets and feeds, with a plan first and a way to take it back.
- Forms, and opt-in page views and Core Web Vitals.

**Going online**

- Static publishing: served by Gesso, as a folder or a zip, or sent to Cloudflare Pages, Cloudflare Workers with R2, Netlify, S3 or R2, or a webhook.
- Checks before publishing, search titles, social cards, canonicals and redirects.
- Reviews, required approval, scheduled publishing, releases, end dates, a calendar, comments and suggested texts, and one list of what waits for a person.
- Preview links to a draft or to the whole draft site, with an end date, an optional password and comments by guests.

**People**

- Email and password accounts, passkeys, two-step sign-in that owners can require, and sign-in with an OpenID Connect provider, with roles by group.
- Five roles, and roles of your own for the whole site or a part of it. An audit log with filters and CSV export.
- Timed access for support, and deleting everything.

**Many locations**, as add-ons

- A page for each location in one website, or a website for each that follows one brand. One change for all of them or for some, services with exceptions, and what each may write itself.

**AI, if you want it**

- With a key of your own, the AI drafts and changes texts and pages. AI apps such as Claude and ChatGPT can read the site and suggest changes over MCP. A person keeps or discards each one.

**For developers**

- Published content over REST (`/api/v1`) and GraphQL (`/graphql`). With a key, programs also write and publish. A client for TypeScript, a command line, and signed webhooks with retries, also as messages for Slack and Discord.
- Eleven first-party extensions, and add-ons from others that do only what an owner allows.

**Running it**

- One program and one folder, with SQLite inside. A container image without a shell that does not run as root.
- Backups by themselves in the night after a day with changes, restoring one from the browser, moving a site to another server and back, closing a site for a while, a storage limit, and details for monitors.

The [docs](https://docs.gessocms.com) show how each of these works. If you would rather
not run a server, the website says what [we run for you](https://gessocms.com/pricing).

## What is being worked on

- **Large websites.** Lists, search, statistics, restoring and restarts with thousands of posts. What it has brought is in [BENCHMARKS.md](BENCHMARKS.md) and in the changelog.
- **The comparison with other systems again**, with the program that ships, with 500 and 10,000 posts, and with every system in the same run. The scripts are in [bench/](../bench/README.md). What was measured before is in [benchmarks/](benchmarks/README.md), with what that run cannot say.

## What is planned

- **Homebrew:** a tap, so that `brew install gessocms/tap/gesso` works. Each release has the formula already.
- **Packages for Windows:** a Scoop manifest or a winget package.
- **Hosts that we tried ourselves:** the files for Railway, Render, Fly, Coolify and CasaOS in [deploy/](../deploy/README.md) are written from the documentation of each host. Each has to be started there, and corrected where it does not fit.
- **An example for Traefik**, next to the ones for Caddy and nginx.
- **Shell completions** for bash, zsh and fish.
- **The license of add-ons:** which licenses the program of an add-on can have is [not decided](LICENSE_FAQ.md).

Several of these are small enough for one day. [GOOD_FIRST_ISSUES.md](GOOD_FIRST_ISSUES.md)
says what each needs and when it is done.

## What is not planned

None of this is on the list above. If you depend on it, another system is the better choice.

- **A shop, bookings, courses.** Nobody can pay in Gesso. A button can lead to a payment service.
- **Members, paid subscriptions and newsletters.** The sign-up form of another service [can stand on a page](https://docs.gessocms.com/build/outside-code/).
- **Comments from visitors.** Gesso has none of its own.
- **A store for add-ons.** An add-on is a file that an owner installs.
- **SCIM.** People can sign in with their company account. When somebody leaves, remove them in Gesso too.

And [what we will not do](https://docs.gessocms.com/run/security/#what-we-will-not-do):

- Load native plugins (`.so` or `.dll`) into the program.
- Send the AI keys of people through a service of ours.
- Put anything from an AI online that no person has kept.
