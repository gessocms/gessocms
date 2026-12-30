+++
title = "Get your first site online"
description = "Home leads you through what is left: your own details, the pages, and the button that publishes them."
weight = 32
[extra]
picture = "Home of a new site, with the details to replace and the pages to look at"
caption = "The list stays until somebody can open your home page."
group = "Begin with a whole site"
+++

1. **Choose a starting point**
   Name the site and choose what comes closest. For a local business, say what it does.
2. **Type your own details**
   **Home** lists what the example made up, such as a phone number. Yours takes its place everywhere.

<!-- picture -->

3. **Read and change the pages**
   Each page says what is still from the example, and each line leads to its place.
4. **Choose the button below the list**
   It puts the pages you ticked online.
5. **Set the address of the site**
   Under **Settings**, then **Site**. Feeds, search engines and shared links need it.

## What Home checks

As long as nobody can open your home page, **Home** shows what is left to do.

1. **Your own details.** A starter comes with made-up ones, such as a phone number or an email address. Type yours: each one is saved when you leave its field, and replaces the made-up one wherever it appears in the drafts, also in the link that calls a phone number. If the starter has a place for a map, you can choose to show your address there. It is off at first, because visitors then load the map from Google. Without a detail of yours, the made-up one stands there again. **Undo** brings the example back, except where you wrote something else since.
2. **The pages visitors will see.** Each page says what is still from the example. **Read and change these texts** lists it, and each line leads to its place. A page is ticked by itself once all its facts are yours and you said what your business does: what is left are then our suggestions for your trade. A page with made-up facts, such as prices, a phone number or a promise, waits until you change them or tick it yourself. The same holds for a page with words for another trade, and for every page of a business that is **something else**. Gesso looks for the texts of its starters and ready-made sections, and cannot tell whether your own texts are right.
3. The button below puts the pages you ticked online, and says so when they still have words that we suggested or made-up details. It never puts more of the example online than it says, also when somebody changed the pages in the meantime. The line beside it names pages that your links and buttons lead to and that you left out. Example posts stay drafts until somebody publishes them.

With the site online, **Home** keeps a short list of what is still open: a button that leads to a page nobody can open yet, made-up details that visitors read, such as a phone number, words and pictures that are still our suggestions, a list of posts that the menu does not lead to. Gesso changes none of it by itself. Home also asks for the web address if the site has none, because feeds and search engines need it.

## If it went wrong

- **A page cannot be ticked?** Something made up is still in it, such as a price. Open **Read and change these texts**.
- **You chose the wrong starting point?** An owner can [delete everything](@/run/close.md#delete-everything) and begin again. That removes all of the site.
- **You have a site already?** Choose **import your content** on the first screen: see [Move from WordPress](@/run/wordpress.md), [Move from Ghost](@/run/ghost.md) or [others](@/run/import.md).

## The starting points

1. Open the editor before sharing the server with anyone. On a loopback bind with a localhost origin, the first person to finish setup becomes the owner. If the process listens on a non-loopback address (including the Docker image), uses a public `--origin` (for example behind a reverse proxy), or you set `GESSO_SETUP_TOKEN`, the setup form also asks for that token. The process prints a generated one-time token to stderr when `GESSO_SETUP_TOKEN` is unset and that gate applies.
2. Enter your display name, email, and a password of at least 15 characters. Choose **Create account**. Save the recovery key Gesso shows once: with it you get back in if you forget your password, one time.
3. Enter your site name. The starters show it as you type. Gesso puts it in the header and footer of every page. The brush beside the form [takes its shape](#the-brush) from this name.
4. Choose a starter and select **Create site**. For a local business, say what it does: flowers, hair and beauty, food and drink, repairs and trades, or something else. The pages then begin with texts and pictures for that trade. **More starting points** shows all of them: **Local business**, **Restaurant**, **Blog**, **Portfolio**, **Blank**, **Architecture or design**, **Club or association**, **Event**, **Product launch**, **Journal**, **Handbook** and **Changelog**. Each one brings colors, a font and a menu. Architecture or design, Blog, Journal, Changelog and Club or association also bring content types with sample items to replace. The samples are drafts until you publish them. The texts, the menu, the addresses and the questions of the forms are in English, Portuguese or Spanish. If you use the editor in another language than English, the form asks which language your pages will be in, and Gesso tells browsers and search engines so. In every other language the starter begins with its English texts: replace them before you go online. Ready-made sections and new pages follow the language of the site too. No native speaker has read the Portuguese and Spanish texts yet. The posts and releases of Blog, Journal and Changelog have pages of their own and a feed. Local business brings a form, a place for a map and four drawings for your library. Restaurant and Club or association bring a form and two drawings each. Handbook has a search box, and each of its articles lists its headings. Every text and picture on the pages of a starter is an example until you change it. The next screen lists them, and Gesso names those that are left before you publish. To move a site you have, name it and choose **import your content** instead. See [All about importing](@/run/import.md).
5. **Home** opens with [**Put your site online**](#what-home-checks). Publish from there, or open a page and edit it first.

## Where everything is

**Home** says what waits for you, such as a page to review or an answer to a comment, lists your own drafts, the last edited first, and shows what goes live next. It has the latest six, and **All drafts** up to a hundred. A draft stays there until it is online, planned or in the trash. Start a page or a post there. Use the search field at the top or press Command+K or Control+K to find any page or item, start a new one, or go to another screen.

The menu holds what your role can use. Each content type has an entry of its own, also a new one. With more than six, those after the fifth are under **More content**. **Messages** appears once the site has a form, for owners and for [editors who may read them](@/run/roles.md#may-read-form-messages). On a phone, posts and pages are in a bar at the bottom, and **Go to** opens the menu.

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

Under **Pages**, search by title or path and filter by [where a page stands](@/write/publish.md#what-the-label-says). **Changes not published** means that visitors see an older version. **Preview** shows the latest draft, including those changes. On larger screens, switch to **Phone** to check narrow layouts.

## The brush

Gesso is the white coat that painters brush on a canvas before the first color. The drawing beside the sign-in form is that brush: it has just laid a stroke, and its tip rests in an orange dot, the first color, which is also the full stop in the Gesso wordmark. Every site name gives the brush its own bristles, handle, lean and stroke, so you learn to recognize your own sign-in page. Move the pointer over the drawing to paint. Press and drag to paint in color. The strokes dry and disappear. The brush covers the dot and turns away while you type a password, and it is only told that something was typed, never what. If your device asks for reduced motion, you see a still picture.
