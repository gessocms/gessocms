+++
title = "First site"
description = "Run gesso, create the owner account, and open the editor."
+++

## Run it

From a clone of the repo:

```sh
(cd editor && npm ci && npm run build)
cargo run -p gesso-server
```

Or the [Docker image](@/install.md#docker). Open `http://localhost:4848`. Until you publish a page, Gesso redirects `/` to `/editor/`.

Use `localhost`, not `127.0.0.1`. Email and password sign-in work on either, but optional passkeys are bound to `--origin` / `--rp-id` (defaults `http://localhost:4848` and `localhost`). Browsers treat `localhost` and `127.0.0.1` as different sites.

## Create your owner account

1. Open the editor before sharing the server with anyone. On a loopback bind with a localhost origin, the first person to finish setup becomes the owner. If the process listens on a non-loopback address (including the Docker image), uses a public `--origin` (for example behind a reverse proxy), or you set `GESSO_SETUP_TOKEN`, the setup form also asks for that token. The process prints a generated one-time token to stderr when `GESSO_SETUP_TOKEN` is unset and that gate applies.
2. Enter your display name, email, and a password of at least 15 characters. Choose **Create account**. Save the recovery key Gesso shows once: with it you get back in if you forget your password, one time.
3. Enter your site name. The starters show it as you type. Gesso puts it in the header and footer of every page. The brush beside the form [takes its shape](#the-brush) from this name.
4. Choose a starter and select **Create site**. For a local business, say what it does: flowers, hair and beauty, food and drink, repairs and trades, or something else. The pages then begin with texts and pictures for that trade. **More starting points** shows all of them: **Local business**, **Blog**, **Portfolio**, **North Studio**, **Blank**, **Restaurant**, **Club or association**, **Event**, **Product launch**, **Journal**, **Handbook** and **Changelog**. Each one brings colors, a font and a menu. North Studio, Blog, Journal, Changelog and Club or association also bring content types with sample items to replace. The samples are drafts until you publish them. The texts of all starters are in English. If you use the editor in another language, the form asks which language your pages will be in, and Gesso tells browsers and search engines so: replace the English texts before you go online. The posts and releases of Blog, Journal and Changelog have pages of their own and a feed. Local business brings a form, a place for a map and four drawings for your library. Restaurant and Club or association bring a form and two drawings each. Handbook has a search box, and each of its articles lists its headings. Every text and picture on the pages of a starter is an example until you change it. The next screen lists them, and Gesso names those that are left before you publish. To move a site you have, name it and choose **import your content** instead. See [Import](@/import.md).
5. **Home** opens with [Put your site online](#put-your-site-online). Publish from there, or open a page and edit it first.

To end your session, open your name at the bottom of the menu and choose **Sign out**. To return, sign in with your email and password. Add a passkey later under **Account → Security** if you want device sign-in.

### Put your site online

As long as nobody can open your home page, **Home** shows what is left to do.

1. **Your own details.** A starter comes with made-up ones, such as a phone number or an email address. Type yours: each one is saved when you leave its field, and replaces the made-up one wherever it appears in the drafts, also in the link that calls a phone number. If the starter has a place for a map, you can choose to show your address there. It is off at first, because visitors then load the map from Google. Without a detail of yours, the made-up one stands there again. **Undo** brings the example back, except where you wrote something else since.
2. **The pages visitors will see.** Each page says what is still from the example. **Read and change them** lists it, and each line leads to its place. A page is ticked by itself once all its facts are yours and you said what your business does: what is left are then our suggestions for your trade. A page with made-up facts, such as prices, a phone number or a promise, waits until you change them or tick it yourself. The same holds for a page with words for another trade, and for every page of a business that is **something else**. Gesso looks for the texts of its starters and ready-made sections, and cannot tell whether your own texts are right.
3. The button below puts the pages you ticked online, and says so when they still have words that we suggested or made-up details. It never puts more of the example online than it says, also when somebody changed the pages in the meantime. The line beside it names pages that your links and buttons lead to and that you left out. Example posts stay drafts until somebody publishes them.

With the site online, **Home** keeps a short list of what is still open: a button that leads to a page nobody can open yet, made-up details that visitors read, such as a phone number, words and pictures that are still our suggestions, a list of posts that the menu does not lead to. Gesso changes none of it by itself. Home also asks for the web address if the site has none, because feeds and search engines need it.

### The brush

Gesso is the white coat that painters brush on a canvas before the first color. The drawing beside the sign-in form is that brush: it has just laid a stroke, and its tip rests in an orange dot, the first color, which is also the full stop in the Gesso wordmark. Every site name gives the brush its own bristles, handle, lean and stroke, so you learn to recognize your own sign-in page. Move the pointer over the drawing to paint. Press and drag to paint in color. The strokes dry and disappear. The brush covers the dot and turns away while you type a password, and it is only told that something was typed, never what. If your device asks for reduced motion, you see a still picture.

## Work with pages

Choose **New page**, give it a title, then pick **Blank**, **Article**, or **Offer**. Its web address is made from the title unless you write another. In **Edit**, click text on the page, or choose **List** on a phone. **Add something here** in the panel inserts text, links or images. Switch to **Build** for layout controls. Tap outside a text field to apply the change.

**Home** says what waits for you, such as a page to review or an answer to a comment, lists your own drafts, and shows what goes live next. Start a page or a post there. Use the search field at the top or press Command+K or Control+K to find any page or item, start a new one, or go to another screen.

The menu holds what your role can use. Each kind of post has an entry of its own, and **More content** leads to the others. **Messages** appears once the site has a form. On a phone, posts and pages are in a bar at the bottom, and **Go to** opens the menu.

| In the menu | What is there |
| --- | --- |
| **Home** | What waits, your drafts, what goes live next, **Statistics** |
| **Posts**, or what your posts are called | The list, the **Calendar**, and what belongs to them, such as authors and tags |
| **Pages**, **Media** | Every page and every file |
| **Messages** | Forms and their answers |
| **Design** | **Colors and fonts**, **Menu and footer**, **Shared parts**, **Layouts**, **Content types** |
| **Settings** | **Site**, **People**, **AI**, **Add-ons**, **Connections**, **Import**, **Backups**, **Activity** |
| Your name | Your account, and **Sign out** |

Design is for owners and for editors who may change the design. Other editors find **Menu** in its place. Settings is for owners. **Settings → Site** has the web address, the language and the state of the live site. **Your own details** there changes a phone number, opening hours or an address in every place at once, as a draft that you publish. Renaming the site there does not change page titles or URLs. Links and bookmarks to the screens of earlier versions still work.

**Settings → Add-ons** includes page templates and content types bundled with Gesso. Choose **Use template** to start a draft. For a content type, choose **Add**, name the content type, then select **Add it** and open it to add items. Installation creates an empty content type, the layout of its items and a page that lists them. Visitors see that page once you publish the first item. Blocks and programs of other people come in as files, see [Add-ons from others](@/addons.md).

Under **Pages**, search by title or path and filter by [where a page stands](@/publish.md#where-it-stands). **Changes not published** means that visitors see an older version. **Preview** shows the latest draft, including those changes. On larger screens, switch to **Phone** to check narrow layouts.

Choose **History** on a page to see who edited or published it. **Settings → Activity** shows changes across pages. Owners can use **Settings → People** to manage roles, invite collaborators, and revoke unused invitations.

## Reuse content and style your site

Use **Design → Content types** for content that repeats, such as articles or products: see [Content types](@/collections.md). Use **Design → Shared parts** for a section that stands on several pages, such as a call to action: you edit it once, and every page shows the change. See [Shared parts](@/editor.md#shared-parts).

A shared part can also stand at the top or at the bottom of every page. Choose that under **Shared parts**, then **Publish changes**. Under **Design → Menu and footer**, **Add an entry** lists your pages, items and files: type part of a name and choose one, or **Type an address** for another website. Drag or use the arrows to reorder links, and choose **Put under the entry above** for a child link.

### Header, footer and menu

Under **Design → Menu and footer** you also set the header and footer that Gesso draws around every page. The header shows the site name and the menu, and can have a button, such as **Book a table**. **Choose a logo** puts a picture of your library in place of the name; the name stays as its description. On phones, and whenever the menu does not fit, it folds into a **Menu** button that works without JavaScript. The footer shows the site name, a line of your own and, if you like, the menu again, with its child links. Both take their font and colors from **Colors and fonts**. The menu on the live site leaves out links to pages that are not published yet. Gesso says below a link when its page is still a draft, or when no page has that address.

A site made with an earlier version keeps its plain list of links. Choose **Use the site header** to change it, then remove any header your pages have of their own.

### Colors and fonts

**Design → Colors and fonts** sets the font, the text, paper and button colors, and the space around pages, and holds the [names and styles](@/editor.md#colors-and-fonts) that blocks can use. Gesso works out the other shades, such as the color of small notes, so that they stay readable, and warns you when text and paper are too close. In the page editor, color fields offer the colors of the site by name (**Accent**, **Quiet text**). A block that uses one changes with it.

A page with a font or colors of its own does not follow them. **Colors and fonts** lists those pages. **Start from the look of the home page** takes them from what you have. **Use these colors and fonts on N pages** takes the font and colors off the drafts. Each page keeps a copy from before in its **History**. A single text with a color of its own keeps it. Gesso names the ones that are hard to read, there and before you publish a page. Your live site changes when you publish the pages.

Choose **Publish changes** before leaving these screens. The menu, header, footer, colors and what stands around every page have no draft: they are on your published pages right away. A shared part has a draft of its own, which you publish like a page. **History** beside the button shows the last 20 looks on a page of your site and says what differs, and **Bring this look back** puts one online again. A folder you made with `gesso publish --out` changes when you [export again](@/publish.md).

## Collect responses

Open **Messages** and choose **New form**. Before the site has a form, the menu leaves Messages out: find it with the search field at the top. Add up to 30 fields. Share the public link from your running Gesso server, or put the form on a page with the **Form** block. Anyone with the link can submit while the form is open. Only the owner can read, export or delete them. **Messages** shows them with the newest first, and the number beside it counts what you have not read yet. Closing a form stops submissions and preserves existing responses in the database. A form stops accepting responses at its cap instead of deleting older leads. A copy of the site on another host sends its forms to your Gesso server, which has to be running.

## Check activity and connect apps

**Statistics** is at the bottom of **Home**.

**Statistics → Your work** counts page creation, edits and publishes for existing pages over 7, 30 or 90 days in UTC. It omits days with no activity. These numbers measure editorial work.

**Statistics → Google** checks page titles and URL slugs, including drafts. Choose a page for a five-point checklist covering title length, uniqueness, URL, main heading and image descriptions. **Edit page** opens the draft. Return to **Google** after saving and choose **Recheck page** to refresh the results. Review blank image descriptions individually because decorative images can do without a description. The check reads the editor’s current block tree. It cannot see the final deployed markup, shared header and footer, or changes made outside Gesso.

### Measure visits and performance

Counting starts off. As owner, open **Statistics** and choose **Count visits**. Gesso adds the script to the site it serves and rebuilds it; there is no tag to paste. If you serve a `gesso publish` folder from your own web server, forward `POST /metrics/{site_id}` to Gesso on the same origin, preserving the host. ZIP downloads and deploys to static hosts leave the script out. Turn it on only if your consent rules allow it.

The script sends one page view per document load and measures loading (LCP), interaction latency (INP) and layout shifts (CLS). The random ID joins readings from the same load. A reload counts again. The script ignores browsers signaling Do Not Track or Global Privacy Control. It sends no cookies, query parameters, fragments or persistent visitor IDs. It also sends the homepage or one simple URL slug, so views can be shown per page. The reporting database stores the day, site, view ID, readings and the ID of the matching published page or item. The later pages of a list count for its first. Tags added by hand before continue to work. Server access logs are separate.

Open a tracked page, interact with it and switch tabs, then open **Statistics → Speed**. It shows the 75th percentile and sample count for each metric. Missing readings display a dash. Browsers may omit metrics, particularly INP on pages without interactions. The report includes up to 90 UTC days. Older data is pruned when a new view arrives. **Stop counting and delete the numbers** clears the site’s measurements and takes the script out of the served site.

The UTC chart includes zero-view days. **Every day as a number** opens an accessible table. Under **Views by page**, select a page to filter the chart and ratings, then **All pages** to reset. Unassigned traffic includes older tags and unknown or removed pages. Ratings use the [Core Web Vitals thresholds](https://web.dev/articles/defining-core-web-vitals-thresholds) on unrounded readings. Check sample sizes before drawing conclusions.

The collector accepts public input. Apply request limits at the public proxy and treat results as estimates. Counts can include automated visits and exclude visitors blocking scripts.

### Connect apps

In **Settings → Add-ons → Tools**, install first-party exporters such as **RSS feed**, **llms.txt**, **JSON-LD Article**, **Table of contents**, **Reading time**, or **Home link**. They apply on the next static export. Use **Settings → Connections → Content API** to test the public [REST and GraphQL endpoints](@/api.md) for the current host. The catalog does not download third-party code.

## Manage your profile, passkeys and devices

Open your name at the bottom of the menu and choose **Edit profile** to change your display name. Your email and original account name stay the same for password sign-in.

Password is the default. Optional passkeys live under **Account → Security**. To add one, choose **Add passkey**, give it a recognizable name, confirm your current password, and follow the browser prompt. You can register up to ten. Removing a lost key signs out your other sessions. Removing a passkey from Gesso leaves its local copy in your password manager.

Open **Account → Devices** to see active browser sessions, when they started and when they expire. Browser labels are estimates. Earlier sessions may just say “Browser”. Select **Sign out session** for one session or **Sign out other sessions** for all except the current one.

## Password access and recovery

1. Open **Account → Password and recovery**. Note the account name shown above the form.
2. Change the password there if you need to. Changing it with no passkey asks for the current password; changing it with a passkey asks for a passkey assertion. You cannot disable the password unless at least one passkey remains. Save the single-use recovery key in a password manager or another secure place. Anyone with this key can reset your password. Gesso shows it once.
3. Next time, sign in with your email (or account name) and password.

If you forget your password and still have a passkey, sign in with it and set a new password. If you have the recovery key, choose **Use a recovery key**. Enter the key and a new password, save the replacement key, then sign in with the new password.

Resetting with a key signs out every session. Changing or disabling your password from Account signs out other sessions. **Sign out other sessions** also works without changing your password.

Gesso has no email reset flow. Treat the recovery key like a password. If you lost the key too, see [Lost access](@/auth.md#lost-access).

For a second step after the password, open **Account → Two-step sign-in**. See [Two-step sign-in](@/auth.md#two-step-sign-in).

## Invite a teammate

As the owner, open **Settings → People**. Choose **Viewer** for read-only access or **Editor** to allow editing and publishing. For an editor, tick **May change the design** if they should also see the screens for colors, layouts and content types. Select **Create invite link**, then **Copy link**. Share it privately. Each link works once and expires after 72 hours.

Open the link in a signed-out browser profile, enter a name, email, and password. A localhost link only works on the computer running Gesso. To invite someone on another computer, host the editor at a shared HTTPS address and configure its origin.

## Stop the server

Stop the process with Ctrl-C. Data stays in `./data` (`gesso.db`, `media/`, `backups/`, and the built site in `public/`). Docker stores the same files in the `/data` volume.

## What you get

In the page editor: canvas, layers, and the Design / Pages / AI tabs. Choose **Menu → [Media](@/editor.md#media)** to open your library. **Menu → New page** creates a page (on an empty database it also creates a default site, so you do not need an import to start). **Publish** opens a panel that says what visitors will see. **Menu → History** shows earlier versions and brings them back.

The binary ships its starters (`local-business`, `chain`, `restaurant`, `club`, `event`, `north-studio`, `product-launch`, `blog`, `journal`, `portfolio`, `handbook`, `changelog`, plus `blank`) as JSON: colors and fonts, a menu, pages, content types with sample items, and a list of what is made up in them (`samples`). `GET /api/editor/templates` lists them once you are signed in. The first screen offers these starters before the site is created.

## Also in the binary

| | |
| --- | --- |
| Static publish | [Publish](@/publish.md) — `gesso publish --out dist` |
| Public REST / GraphQL | [API](@/api.md) — published content only |
| AI that calls a provider | [AI](@/ai.md) |
| Zip import | `POST /api/editor/import` with a `file` part. HTML and CSS only. No remote fetches. |

Then: install, run `gesso`, create an account on `localhost`, edit, publish.
