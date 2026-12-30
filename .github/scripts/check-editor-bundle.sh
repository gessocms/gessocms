#!/usr/bin/env bash
# Fail if the editor's initial JS (what index.html loads up front) or one of the
# separately loaded on-demand entries exceeds its gzipped size budget.
#
# Initial JS = every <script src> and <link rel="modulepreload"> in
# editor/dist/index.html, plus the chunks those files import statically.
# The on-demand entries (ON_DEMAND below: assets/signin.js, loaded by main.tsx
# only when nobody is signed in; assets/media.js, loaded by the Media button on
# first click; assets/pages.js, loaded for Publish and New page;
# assets/pageAddress.js, loaded to rename a page or make it the home page;
# assets/publish.js, loaded when publishing needs a decision, and assets/changes.js,
# loaded from there to show what the draft changes;
# assets/saves.js, loaded before a page opens (undo, saving, presence);
# assets/lost.js, loaded when changes of somebody else came in, to say whose words were kept;
# assets/review.js, loaded to read what an app suggests;
# assets/reviewBar.js, loaded to decide about the draft of a colleague;
# assets/release.js, loaded for the address of a release, and assets/later.js, loaded when
# somebody wants an end date or a release for something;
# assets/library.js, assets/sharedParts.js and assets/team.js, loaded by the dashboard;
# assets/templates.js, loaded by the page library and the Pages tab for the
# designs of item pages, and assets/templateBar.js, loaded with such a design to
# choose the item it is shown with;
# assets/savedTemplates.js, loaded by Layouts and by the menu of a page, and
# assets/templateFiles.js, loaded from there to use or make a template file;
# assets/addonFiles.js, loaded by Add-ons for those that other people made;
# assets/brand.js, loaded by Locations or Head office: one brand with many websites;
# assets/live.js, loaded with pages.js to say whether the live site is current;
# assets/connect.js, loaded by AI apps: how to connect one, and the list;
# assets/apiKeys.js, loaded by the API keys tab of the settings, and assets/sites.js by
# the one for other sites;
# assets/consent.js, loaded when an app asks a person to connect it;
# assets/site.js, loaded by Settings for the site name, address and language;
# assets/dashboard.js, loaded for the signed-in home route;
# assets/devices.js, loaded for profile and passkey settings, and assets/sessions.js
# for the devices of an account;
# assets/sso.js, loaded by the sign-in page when an identity provider is set up,
# assets/ssoAccount.js, loaded by the account for the same, assets/arrivals.js, loaded when a new browser signed in or
# a provider sent somebody back, and assets/signInRules.js, loaded by the team
# screen for sessions and the identity provider;
# assets/demo.js, which the server of the public demo puts into the page of its visitors and nobody else loads;
# assets/playground.js, the same for the public playground;
# assets/password.js, loaded on demand for password access;
# assets/arrive.js, loaded by the first screen to take a site in, and for somebody
# from support, and assets/host.js, loaded by Settings for closing a site, access
# for support, the time of the audit log, a backup for another server and deleting,
# and assets/restore.js, loaded there to put a backup in place of the site;
# assets/twofactor.js, loaded for two-step sign-in settings and enrolment;
# assets/brushPanel.js, the brush next to the name of the first site, and
# assets/brush.js, which brings the brush to life once the form works;
# assets/account.js, loaded by the Account button on first click, and
# assets/preferences.js from there for email choices;
# assets/versions.js, loaded by the History button on first click, and assets/bothSides.js,
# loaded there and for the changes of a draft to show two states beside each other;
# assets/share.js, loaded by "Share a preview" in the menus of pages and items,
# and assets/links.js, loaded by Settings for every link of the site;
# assets/languages.js, loaded on a site with several languages to translate it;
# assets/manyPages.js, loaded to publish or take away several pages at once;
# assets/ai.js, loaded by the AI tab, and assets/assist.js, loaded by every button that
# asks the AI of the editor for something; assets/content.js, loaded by the Pages
# tab; assets/collections.js, items.js, item.js, itemPanels.js and schema.js, loaded
# by the screens of the content workspace;
# assets/locations.js, locationParts.js and locationRules.js for the shops of a chain; assets/palette.js, loaded for Search;
# assets/design.js, loaded by the Design tab, and assets/designMore.js, loaded for
# "All settings" there and for a style in Colors and fonts; assets/night.js, loaded
# while the canvas shows dark mode; assets/contentFields.js,
# loaded by Design and Quick Edit for inspector content controls, with
# assets/partFields.js for what a page says itself in a shared part and
# assets/partLooks.js for the other looks of one,
# assets/sections.js to choose a ready-made section, assets/sectionTrees.js with its blocks,
# assets/ownFields.js for icons, videos, forms and the like, assets/addonFields.js for
# blocks of add-ons, with
# assets/iconPicker.js to choose an icon,
# assets/bind.js for the menu that connects a block to a field and
# assets/listFields.js for the settings of a collection list; assets/edit.js, loaded by
# the layers add/remove tools; assets/move.js, loaded with the layers tree for
# drag-and-drop; assets/canvas.js, loaded with the editor shell;
# assets/hands.js, the tools around a block on the canvas, which loads them into
# its sandbox, and assets/act.js, which does what they ask for; assets/craft.js, assets/bench.js
# and assets/actions.js, what only Build has around them;
# assets/richtext.js, loaded with the first rich text field, and
# assets/write.js, the same editor for text that is written on the canvas, which
# loads it into its sandbox; assets/asks.js, loaded when that text wants a
# picture, a page or an upload;
# assets/markdown.js, loaded when Markdown is pasted into one) each
# have their own budget, counting the entry plus any chunk it imports statically
# (without the files that both sets of shared files have, see WORKSPACE and PAGE below)
# that the initial load does not already have, and the stylesheets those files
# link themselves (see linkOwnStyles in editor/vite.config.ts).
# They are the ONLY assets an initial file may load at runtime. To add one,
# list it in ON_DEMAND with a budget; nothing else about the checks relaxes.
#
# Runtime loads are detected by scanning every initial file for:
#   - import(...) calls: a plain string/template literal must resolve to an
#     ON_DEMAND entry; any other specifier (a variable, a concatenation, a
#     literal that names another file) fails, since it cannot be vouched for.
#     Each import( must also be parseable (no nested parentheses in its
#     argument), otherwise the script fails rather than guess.
#   - import.meta.url (new URL(..., import.meta.url) asset/worker loads) and
#     Vite's preload helper (__vitePreload / __vite__mapDeps), which load files
#     named in dependency lists.
# Not detectable: a URL assembled at runtime and passed to fetch() or inserted
# as a <script>; the minified output has no reliable shape for that. Code review
# must keep such loads out of the initial entry.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST="${ROOT}/editor/dist"
# 15 KB gzipped for the initial bundle. The layer tree is part of this number.
# Raise this on purpose when a feature needs more JS, and say why in the PR;
# do not let the bundle grow by accident.
MAX_BYTES="${EDITOR_JS_BUDGET_BYTES:-15360}"
# Initial CSS is every stylesheet linked from index.html plus any .css the
# initial JS graph imports statically. Raise on purpose when the shell needs
# more CSS; do not let it grow by accident.
MAX_CSS_BYTES="${EDITOR_CSS_BUDGET_BYTES:-20480}"
INDEX="${DIST}/index.html"
# The gzip of Linux packs a few of the files below up to 60 bytes worse than the one of a Mac, where most budgets
# were measured. This is for that alone: what the first screen loads has no such room, and on a Mac nothing has.
if gzip --version 2>&1 | grep -q Apple; then ROOM=0; else ROOM=96; fi
# On-demand entries and their gzipped budgets (entry + its own static chunks).
# Every entry with a form counts the two shared chunks that keep typed input:
# ui/unsaved.ts (0.6 KB, asks before it gets lost) and ui/fieldErrors.tsx
# (1 KB, shows a refusal at its field). A browser loads each of them once.
# Every request to the server (0.6 KB) is counted here and not in the first load.
# Every screen of the workspace counts the frame they share: the title with its actions,
# the one way to say that something did not work, the rows shown while it loads, the menu
# behind the three dots and dates (2 to 4 KB, more for those that had none of it before).
# A browser loads these once too, with the first screen.
# Every screen counts what all of them share and a browser loads once: the frame with its
# title, waiting and problems (4 KB with styles), and the way to the server (0.7 KB), which
# the first load does without. AI apps, preview links, sessions and the identity provider
# have that frame too.
# Roles of the site's own: whoever works on a part of the site is not shown what is about all of it.
# Every screen asks the same line for that, and names six more events and the role itself (0.1 KB in
# 22 of them). The screens that give a role choose among those of the site too (1.5 KB, see team.js).
# A dialog that is a form starts in its first field and not on the button that closes it (0.1 KB in all that share it).
# Sizes in rem, so that every text follows the size that somebody chose in the browser, and frames that stay
# as wide as the window then (0.1 KB in all that share the styles of a screen).
# A note that something was not saved goes away once it is (0.1 KB, shared by all that save), and what opens
# the site knows whether its public address answers (shared by all that publish).
# Since the shared code comes in a few files instead of one for each pair of screens, all of these are
# measured anew. Some got less, and some more, because a file holds more than the one screen needs.
# Files and bytes with their styles, at 1a73c5af and now: the workspace 61 with 63.6 KB and 14 with
# 63.3, a post 97 with 232.5 and 28 with 233.0, and the page editor 65 with 65.5 and 24 with 74.0.
# The page editor carries 8.5 KB more, which is 3 ms at 20 Mbit/s, and saves the waiting for 41 files.
# Measured anew once writing for two people, galleries and callouts, publishing several pages, other sites and
# code from other services were in one program: each came with a budget for itself, and they share files, so
# together most weighed 0.1 to 1.3 KB more than any of them allowed. Each budget is now less than 90 bytes
# above what the file weighs, which is the next step of 64 with some bytes for the names of the build.
# Then the shared files got what names a lost change, the space around a problem at a field, and choices that
# keep their place with large letters (about 0.1 KB in 29 of them, without a line of its own below).
# Every change without a draft can be sent for review: the names of these kinds and the way back after sending are in
# the screens that make them and in what they share (0.1 to 0.3 KB in 28 of them, without a line of its own below).
# 29 December 2026: twenty of these got 64 to 192 bytes more, once, for asking somebody to approve any kind of
# change, for what a backup has not got, and for the way online without a server.
# A screen that breaks while it is drawn says so in its own place, and the next one opens: 0.1 KB in the files
# that all of these share, for which fourteen of them got 64 or 128 bytes more.
declare -A ON_DEMAND=(
  # Who asks, what changes in one line, where it leads, the note and the buttons, below the text.
  # About 2.5 KB of its own; the rest is shared with the panel that publishes and the history,
  # whose words name where a link in a text leads (0.1 KB).
  # Says states, dark mode, block styles and each look of a shared part (1.2 KB, shared with the history),
  # and each style by its name in the language of the editor.
  # Says of which entry a price is (0.1 KB).
  # Says who was asked and by when, and asks again (1.2 KB).
  # Says of a list that it shows the items next to the one on the page (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/reviewBar.js"]="${REVIEW_BAR_BUDGET_BYTES:-39424}"
  # Profile, five invite roles, and the ways into e-mail choices and two-step sign-in. The language of the
  # editor (0.4 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.3 KB).
  ["${DIST}/assets/account.js"]="${ACCOUNT_BUDGET_BYTES:-15488}"
  ["${DIST}/assets/preferences.js"]="${PREFERENCES_BUDGET_BYTES:-960}"
  # Shows the words of a suggestion as they come, can stop, and says what was used (0.7 KB).
  # Asks before a page is published without the suggestion on its canvas (0.4 KB, and 1.2 KB of the
  # shared dialog, which the page editor has).
  # Waits for the list of changes, which has a file of its own, before anybody can keep them, and gives the focus back (2 KB, most of it shared with every screen).
  # Counts the names of all screens, one more of them.
  # Says that the team shares a key, how often it was asked, and leads owners to teamKey.js (0.5 KB).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/ai.js"]="${AI_BUDGET_BYTES:-26944}"
  # Help with a text, a picture, a summary or a draft, for whoever has entered a key. The entries
  # that offer it hold only the button for it, which shows nothing without a key (0.3 KB shared).
  ["${DIST}/assets/assist.js"]="${ASSIST_BUDGET_BYTES:-5312}"
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/content.js"]="${CONTENT_BUDGET_BYTES:-32896}"
  # Each of these counts what the content screens share (rows, fields, pickers and
  # saving, about 30 KB), which a browser loads once.
  # The content workspace, one entry a screen: the collections and the way to a new one,
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  # Says on the screen More when there is nothing more (0.1 KB).
  ["${DIST}/assets/collections.js"]="${COLLECTIONS_BUDGET_BYTES:-36416}"
  # the list with its search, filters, columns, views and changes of many items, and the
  # drafts that many posts need when they go out together with what is wrong with each (0.4 KB)
  # (also in publish and imports),
  # Links for calls and mail in a text follow the number or address they say (0.9 KB, shared by the three with fields).
  # Says states, dark mode, block styles and each look of a shared part in a comparison (0.5 KB, shared).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Says in which language an entry is (0.2 KB).
  # Knows the types that belong to locations, and shares its dialog for many entries with their list (1.4 KB).
  # Says which of many entries are still those of the example (0.2 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.1 KB).
  # Names each city of a time zone as its people write it, from a list of its own that these screens share (0.4 KB).
  ["${DIST}/assets/items.js"]="${ITEMS_BUDGET_BYTES:-58880}"
  # writing an item, with every kind of field, sorting pictures, alt text, a publication
  # date, saving, comments with names to pick, who is here, the schedule beside Publish, and
  # the way to a preview link (0.3 KB), to the review of a colleague (0.3 KB) and to the help of the AI (0.3 KB).
  # Links for calls and mail follow what they say (0.9 KB).
  # What it shares with a page also makes one from a saved template (0.1 KB),
  # The tools of the text that have no room go behind the three dots (0.1 KB).
  # With the entry for the languages of an item in its menu.
  # Hears at once who else is here and what they save, says when it goes offline or with a release, and chooses reviewers with a day for them (2 KB, shared with publish.js and saves.js).
  # Asks sooner who is signed in while an edit waits for that person (0.1 KB, saves.js too).
  # Asks for what belongs to one location, which is in locationParts.js (0.3 KB).
  # Shows at an entry of head office what cannot be changed there (0.2 KB).
  # Ends a change for many that keeps an old price, from the panel for publishing (0.1 KB, shared).
  # Shares the names of screens, with the one for other sites.
  # Joins the paragraphs of two people, asks where both wrote in one, says who writes in which field, offers the own name as author and names edits after a plan (2.5 KB, half of it shared).
  # Brings back what somebody else decided against, ends a review by publishing for an owner, keeps its bar readable on a phone (0.5 KB),
  # and names each city of a time zone as its people write it (0.4 KB, shared).
  ["${DIST}/assets/item.js"]="${ITEM_BUDGET_BYTES:-64192}"
  # its history with the changed words marked, preview, comments and trash when their button is pressed,
  # with the plan that a trip to the trash ends (2.3 KB: dates in the zone of the site),
  # and what goes back to live with the date it goes back to (0.7 KB),
  # The history says in one line what changed in each version, with the comparison that the page editor has (3.5 KB),
  # and where a link in a text leads (0.1 KB).
  # Any two versions can be compared, and single fields put back (1.4 KB, shared with versions.js).
  # Marks what differs in both of two versions and scrolls them together (0.1 KB).
  # Says states, dark mode, block styles and each look of a shared part in a comparison, so that no change is left unsaid (0.7 KB).
  # Leads from the history to the suggestion that was kept, and says how the live version comes back (0.2 KB). Names entries in changes (0.2 KB).
  # Compares with what was approved last as well (0.2 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Says of a list that it shows the items next to the one on the page (0.1 KB).
  # Shows paragraphs that were not chosen, and what is new since the last look at a review (1.7 KB, half of it shared).
  ["${DIST}/assets/itemPanels.js"]="${ITEM_PANELS_BUDGET_BYTES:-48000}"
  # and the fields and settings of a collection. The three with a form know every
  # kind of file (1 KB, shared).
  # What this browser remembers is a shared file of its own since the dashboard uses it too (0.1 KB).
  # The same links (0.9 KB).
  # The parts it shares with the other screens (0.1 KB), with the button that asks the AI (0.3 KB).
  # Its shared files grew a little.
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Knows the types that belong to locations (0.6 KB, shared).
  # Its shared files grew a little (0.1 KB).
  # Names what the panel does to an approved draft (0.02 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.1 KB).
  # Names each city of a time zone as its people write it, from a list of its own that these screens share (0.4 KB).
  ["${DIST}/assets/schema.js"]="${SCHEMA_BUDGET_BYTES:-60800}"
  # Head office of a chain: the list of its locations, one change for many, who offers what, what they added,
  # and the table as a file, beside the websites of a network. It has the fields of the content workspace and its dialog for many entries.
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.2 KB).
  # Names each city of a time zone as its people write it, from a list of its own that these screens share (0.4 KB).
  # Says what each column of the file is, and changes it by hand (0.4 KB).
  # Sends what it changes for review, and takes up again what came back (1.5 KB).
  ["${DIST}/assets/locations.js"]="${LOCATIONS_BUDGET_BYTES:-66816}"
  # What belongs to one location, below the fields of its entry,
  # Counts only the changes that apply now (0.3 KB, mostly shared).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.1 KB).
  # Names each city of a time zone as its people write it, from a list of its own that these screens share (0.4 KB).
  ["${DIST}/assets/locationParts.js"]="${LOCATION_PARTS_BUDGET_BYTES:-54528}"
  # and what locations may do with a block, in the design panel.
  # Says how many locations have something at a place. Asks the server for that, with files that the editor has loaded already (4 KB, shared).
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/locationRules.js"]="${LOCATION_RULES_BUDGET_BYTES:-36864}"
  # Search in every text and commands over every screen. Loads when it is first opened.
  # Its shared files grew a little (0.1 KB).
  # Leaves out what is about the whole site for whoever works on a part of it (0.1 KB).
  # Knows more everyday words for each screen, and offers Other sites to those who have it (0.4 KB).
  ["${DIST}/assets/palette.js"]="${PALETTE_BUDGET_BYTES:-15744}"
  # The first screen: what waits, own drafts, what goes live next, and the way online.
  # Shares all but 5 KB with the frame below.
  # Offers to draft a post with AI (0.3 KB), and on a phone two states stand below a title.
  # Tells about releases, end dates, due dates and texts that colleagues suggest, and hears of them at once (0.9 KB).
  # Leads to the questions of locations (0.1 KB, shared).
  # Lists planned changes for many locations with what goes live next (0.3 KB).
  # Leads to host.js when a newer Gesso is out (0.2 KB).
  # Leads from a site that only this computer opens to the ways online, and says that work is in no backup (0.1 KB).
  # Says the language of a page where a site has several, and tells the list of the first pages when to ask again (0.1 KB).
  ["${DIST}/assets/home.js"]="${HOME_BUDGET_BYTES:-15936}"
  # Links its own styles (1.3 KB), which used to be in the initial CSS. For pages and items.
  # Deletes what a guest began, after asking (0.2 KB).
  ["${DIST}/assets/comments.js"]="${COMMENTS_BUDGET_BYTES:-6016}"
  # Preview links of a page or an item: making one, the address, and those that are out
  # with whom they are for and what guests wrote with them.
  # 160 bytes more for the second address, on a front end of the site's own.
  ["${DIST}/assets/share.js"]="${SHARE_BUDGET_BYTES:-5184}"
  # The same list for a whole site, in Settings.
  ["${DIST}/assets/links.js"]="${LINKS_BUDGET_BYTES:-3712}"
  # A site with several languages: what is translated, one page beside its translation, the menu and the
  # forms in another language, and the versions of the page that is open. Loads on such a site only.
  # 6.6 KB of its own; the frame of a screen, the fields of the menu and the way to the AI are shared.
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Has words of its own for the menu and the forms, which have no draft (0.2 KB).
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.1 KB).
  # Names the pictures, buttons and texts of the original that a translation lacks, and adds them (1 KB). Says how a translation stands.
  ["${DIST}/assets/languages.js"]="${LANGUAGES_BUDGET_BYTES:-49024}"
  # The way of a new site to its first visitors: own facts, pages, one button. Loads only
  # until the site is online. 4 KB are its own.
  # Names every text and picture that is still from the example, page by page (0.2 KB), stores
  # each fact when its field is left, says what is still suggested (0.5 KB), and asks
  # before a tab closes over a field that is not stored yet (0.7 KB, shared).
  # The parts it shares with the other screens (0.1 KB).
  # Offers the starter for a chain (0.1 KB).
  # Leads to a question that is still open, and says when only this computer has the site (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/start.js"]="${START_BUDGET_BYTES:-36864}"
  # What is still open on a site that is online. For Home and the list of posts; 2 KB are its own.
  # An owner can say that a price which looks like the example is right.
  # Names lists that visitors find empty (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/reminders.js"]="${REMINDERS_BUDGET_BYTES:-34432}"
  # Makes the place for posts on a site that has none, for Home and the search. All but 0.5 KB is shared.
  # Its shared files grew a little.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/startPosts.js"]="${START_POSTS_BUDGET_BYTES:-31360}"
  # The list behind the bell, with what came before and what was decided. Its own part is
  # 1 KB, the rest is shared with the first screen and with requests.js. Counts new messages too (0.6 KB).
  # Tells about releases, end dates and texts that colleagues suggest, and hears of them at once (0.7 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.2 KB).
  # Leads to the questions of locations (0.1 KB, shared).
  # Its shared files grew a little (0.1 KB).
  ["${DIST}/assets/bell.js"]="${BELL_BUDGET_BYTES:-15808}"
  # One review request with everything it would change, whose waiting text goes online
  # with it, and the list of decided ones.
  # Shows a change for many locations as whoever sent it saw it, with the pages as they will look, says why
  # somebody cannot approve it, and what becomes of one that came back (4.5 KB of its own). The rest is shared with
  # the calendar, the content types and the screens of locations, and loads with the first request that is opened.
  ["${DIST}/assets/requests.js"]="${REQUESTS_BUDGET_BYTES:-38272}"
  # What an app suggests: each page before and after in words, on request drawn, the addresses that lead
  # away, and the decision. Loads with the address of a suggestion. 8 KB are its own: the words for what
  # differs between two pages, the frames and saving are what the history and the page editor have too. Files that come with it, the
  # menu and the look, which are online at once, and what somebody lacks the right to keep (0.8 KB).
  # The review says before anybody presses what goes online at once or stays a draft and why, what else waits
  # in the same draft, that visitors still read what was taken back, and brings back what was discarded
  # (1.5 KB, most of it words).
  # Says states, dark mode, block styles and each look of a shared part, opens the tabs that hold a change, and shows both sides in dark mode too (1.7 KB).
  # Values of the whole site and styles have their names in the language of the editor (0.4 KB).
  # Decides about single changes, says before a page is kept whether it can go online, takes one page back, and keeps the changes readable once they are decided; the header and a page do not both offer to take the same thing back (4.6 KB).
  # Says that visitors still see a change that was taken back in the draft only (0.1 KB).
  # Shows texts that colleagues suggest, with a way to take them back, and shares with the bell what hears of others (0.8 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/review.js"]="${REVIEW_BUDGET_BYTES:-55296}"
  # Shown when a change needs somebody's approval first.
  # Asks whom and by when, with the names of who could approve it, and says that nobody else can (1.5 KB of its own).
  # The rest is what the lists of posts, the calendar and the forms of locations share, which is there
  # already where most of these changes are made.
  ["${DIST}/assets/approval.js"]="${APPROVAL_BUDGET_BYTES:-32320}"
  # Begins the week as people do where the reader is (0.2 KB).
  # Moves what is planned to another day, by dragging and by a form, with a way back, and lists
  # releases, days that end and reviews that are due. Shares the time zone and the names of states with publish.js.
  # Shows when changes for many locations begin and end (0.1 KB).
  # Names approved drafts beside the month (0.05 KB).
  # Shows what went online on a day and the days that reviews are wanted for (0.3 KB), and shares the joining of paragraphs (0.9 KB).
  # Has its styles here, which every screen of the workspace loaded before (1.4 KB).
  ["${DIST}/assets/calendar.js"]="${CALENDAR_BUDGET_BYTES:-36544}"
  # The panel that publishes a page, a design or an item: what else goes online, what is
  # wrong with the button that solves it, drafts that go too, the menu, a day in the time
  # zone of the site, the review and its history. Loaded only when there is something to decide.
  # Chooses reviewers and the day a review is needed by, and has the closed line for end dates and releases, whose file is later.js (1.1 KB).
  # Names the release that a draft belongs to and asks before it goes online without the rest, and takes a typed end date along (1 KB).
  # Ends a change for many that keeps an old price, right where it says so (0.3 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  # Says which blocks of the original a translation lacks before it goes online, and shows the chosen day (0.4 KB).
  ["${DIST}/assets/publish.js"]="${PUBLISH_BUDGET_BYTES:-39680}"
  # A release: what is in it, its review, its day, publishing all of it and the way back. Loads with its
  # address, and for the drafts, the look and the calendar that lead to one. About 5 KB of its own.
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Says what kind of thing a draft is, and in which language (0.2 KB).
  # Its shared files grew a little (0.1 KB).
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/release.js"]="${RELEASE_BUDGET_BYTES:-36352}"
  # The day a page or an item goes offline, and the way into a release. Loads when somebody opens
  # that line of the publish panel, or puts the look of the site into a release. About 2 KB of its own.
  # Also opens in a dialog of its own for what is online and has nothing to publish, starts in its first field once that is there, and takes a typed day along (2.8 KB, most of it the shared dialog and the names of states).
  # Shares the names of screens, with the one for other sites.
  # Puts several posts into a release at once (0.4 KB), and shares the joining of paragraphs (0.9 KB).
  ["${DIST}/assets/later.js"]="${LATER_BUDGET_BYTES:-34240}"
  # Links its own styles (0.7 KB), which used to be in the initial CSS.
  ["${DIST}/assets/metadata.js"]="${METADATA_BUDGET_BYTES:-3520}"
  # Texts that are hard to read on the color behind them, for the checklist and Themes.
  # Knows block styles, and looks at dark mode as well (0.9 KB).
  # With the same rules for dark mode as night.js (0.1 KB).
  # Counts the file that turns pages dark, which also turns their sides around (0.4 KB).
  ["${DIST}/assets/readable.js"]="${READABLE_BUDGET_BYTES:-3712}"
  # The checks of titles and addresses. Searches the pages of a large site instead of listing them (0.2 KB).
  ["${DIST}/assets/seo.js"]="${SEO_BUDGET_BYTES:-3200}"
  ["${DIST}/assets/analytics.js"]="${ANALYTICS_BUDGET_BYTES:-4352}"
  ["${DIST}/assets/services.js"]="${SERVICES_BUDGET_BYTES:-1792}"
  ["${DIST}/assets/metrics.js"]="${METRICS_BUDGET_BYTES:-2624}"
  # Not of the editor: the script behind a search box on a published page.
  # Finds every word of every page and loads only the files that a question needs, instead of one
  # large file with the beginnings of all pages (0.5 KB more, some hundred KB less behind it).
  ["${DIST}/assets/search.js"]="${SEARCH_BUDGET_BYTES:-1600}"
  # The same for the search for a location, which only pages with one have.
  ["${DIST}/assets/finder.js"]="${FINDER_BUDGET_BYTES:-1472}"
  # A tab for the add-ons of others, which loads addonFiles.js (0.1 KB).
  # The add-ons of other people are named under Installed as well, with the way to them (1.6 KB, the list and its loading are shared).
  # Says what locations are for and leads to them (0.6 KB).
  # Leads to the screen of an add-on that was installed just now, and tells the menu (0.2 KB).
  # Has the choice of the search file, from the settings of the site, and the kinds of extensions in each language (0.4 KB).
  ["${DIST}/assets/extensions.js"]="${EXTENSIONS_BUDGET_BYTES:-16384}"
  # Add-ons of others: a file to look at, its blocks, what its program may do, its versions. Loads with their tab.
  # Shares the way to the server with the list of what is installed (0.2 KB).
  ["${DIST}/assets/addonFiles.js"]="${ADDON_FILES_BUDGET_BYTES:-7360}"
  # Themes also lists pages that hide the theme and shows what its colors give; Navigation sets up header and footer and says when a link leads nowhere.
  # Chooses the logo of the header (1.3 KB with the notice when the library does not open).
  # With the links to the other languages in the header, and the fields of the menu in a file of their own, which the languages share (0.4 KB).
  # Puts the look into a release instead of publishing it (0.3 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.4 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/appearance.js"]="${APPEARANCE_BUDGET_BYTES:-37888}"
  # Colours, sizes, text and button styles by name, with a page of the site beside them that
  # shows the draft. Shares the fields of a style with design.js. Has names for all ten kinds of
  # value with their use, block styles, dark colours and sizes that grow with the screen (8 KB).
  # Its fields work out sums such as 24+8, and step with the arrows (0.7 KB, shared with design.js).
  # Keeps the English names stored while people read their own (0.3 KB). With the words and the
  # grammar of styles that design.js brings (1.4 KB, shared).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.1 KB).
  # Shows sizes of text in pixels and stores them so that they follow the text size of the reader (0.1 KB).
  ["${DIST}/assets/look.js"]="${LOOK_BUDGET_BYTES:-68352}"
  # The names that fit a field of a style. Loads when somebody opens the list.
  ["${DIST}/assets/namesMenu.js"]="${NAMES_MENU_BUDGET_BYTES:-3008}"
  # The names of pages, items and files a menu can link to. Loads with the first link to choose.
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/linkPicker.js"]="${LINK_PICKER_BUDGET_BYTES:-32384}"
  # Shared parts: the list with where each is used, and the way to a new one.
  # Names parts that stand in other parts (0.1 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  ["${DIST}/assets/sharedParts.js"]="${SHARED_PARTS_BUDGET_BYTES:-14144}"
  # The words, links and pictures of a shared part on one page, and on how many pages it stands. Loads when one is selected.
  # With the look the page wears, and what it leaves out (0.9 KB).
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.1 KB).
  ["${DIST}/assets/partFields.js"]="${PART_FIELDS_BUDGET_BYTES:-52416}"
  # The names of the 48 ready-made sections with the way to find one. Finds the first words of a new one.
  # Makes the posts that three of them list, and says where the footer is (0.3 KB).
  # Opens from "Add content" as well, and names entries in the language of the editor (0.4 KB).
  ["${DIST}/assets/sections.js"]="${SECTIONS_BUDGET_BYTES:-5760}"
  # The blocks of all ready-made sections with the registry, to put one on the page. Loads when the
  # list of sections opens. It was a part of sections.js while there were fifteen.
  ["${DIST}/assets/sectionTrees.js"]="${SECTION_TREES_BUDGET_BYTES:-9792}"
  # Settings of lists, tables with their columns, code, recordings and tables of contents (0.8 KB).
  # Names an entry in the language of the editor (0.1 KB).
  # 320 bytes more for the choice of what an owner let in from other services.
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/ownFields.js"]="${OWN_FIELDS_BUDGET_BYTES:-23104}"
  # The fields and options that the block of an add-on names. Loads when somebody selects such a block.
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/addonFields.js"]="${ADDON_FIELDS_BUDGET_BYTES:-22848}"
  # The other looks of a shared part, and what its blocks leave to pages. Loads above a shared part in Build.
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/partLooks.js"]="${PART_LOOKS_BUDGET_BYTES:-34240}"
  # Every icon that can be chosen comes with it (10 KB).
  ["${DIST}/assets/iconPicker.js"]="${ICON_PICKER_BUDGET_BYTES:-11584}"
  # The messages of every form with what was read, choosing several and deleting them, and below
  # them the forms with their menu, their settings and the way to a new one (10 KB more than the list of forms alone).
  # Answers a message by mail or telephone, and says whether a mail comes for new ones (0.4 KB).
  # The registry of blocks has two more fields (0.1 KB, shared).
  # What it shares with the bell hears at once what others do (0.5 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.3 KB).
  # Its shared files grew a little (0.1 KB).
  # Shares the names of screens, with the one for other sites.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/forms.js"]="${FORMS_BUDGET_BYTES:-38912}"
  # Imports: choosing a file, progress, the report, and what is left to do after it, with
  # the question for the public address and the one about drafts that go out with a page
  # (1.7 KB, shared with items and publish). Its plan loads when there is one to decide on.
  # Tells files that the export spoiled from those that the old site can still give (0.1 KB).
  # The report lists each old page with the new one, what differs, and the minutes of work (1.4 KB),
  # leads to the locations that it made, and tells the menu (0.4 KB).
  # Says when something since then keeps an import from being taken back: a change for many, or who offers what (0.2 KB).
  # Shows Messages in the menu after an import with a form, and the feeds that wait (0.1 KB).
  # Says whether anything differs from the old site before it says that everything is here (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/imports.js"]="${IMPORTS_BUDGET_BYTES:-48896}"
  # The plan with its choices and what stays behind. Counts the styles and lists it
  # shares with the entry above (8 KB), which a browser loads once.
  # Asks about the old look, forms, and what is different at one location (1.3 KB).
  # Counts groups and old feeds as the report does, and says which feeds wait (0.2 KB).
  ["${DIST}/assets/importReview.js"]="${IMPORT_REVIEW_BUDGET_BYTES:-12224}"
  # An old page beside the new one, once somebody asks for it.
  # What it shares with the plan counts old feeds too (0.1 KB).
  ["${DIST}/assets/importCompare.js"]="${IMPORT_COMPARE_BUDGET_BYTES:-5504}"
  # One brand with many websites: locations with groups, values and a table from a file, what is shared,
  # services with exceptions, changes with progress, requests, and the side of a location. The rule for
  # where something is, and the words for a change, are those of locations.js (11 KB, loaded once for both).
  # Says before a change goes out whose drafts go along, what is still the example, and when it begins on each clock,
  # and before one is taken back what disappears (0.3 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  # Names each city of a time zone as its people write it, from a list of its own that these screens share (0.4 KB).
  ["${DIST}/assets/brand.js"]="${BRAND_BUDGET_BYTES:-58176}"
  # The settings screens that Workspace opens one at a time.
  ["${DIST}/assets/webhooks.js"]="${WEBHOOKS_BUDGET_BYTES:-14592}"
  ["${DIST}/assets/mail.js"]="${MAIL_BUDGET_BYTES:-2304}"
  # Names every event: those of sessions and the identity provider (0.2 KB), and those of
  # AI apps and preview links.
  # One whole sentence for each event, instead of a noun and a verb that fit together in English only (3 KB).
  # Its shared files have names of the build in it, which weigh some bytes more or less each time.
  # Says what the server wrote about suggestions and keys in the language of the editor, and leads to the suggestion (0.5 KB).
  # Has the sentences for support, closing, moving and deleting a site, how long entries are kept, and the places support looked at (1.2 KB with
  # the suggestions and templates among them).
  # Names what happened to releases and end dates (0.1 KB).
  # Names keys, releases, roles, languages and add-ons (0.2 KB).
  # Names what happens with the locations of a chain and with a brand network (0.4 KB).
  # Names what happens with the other sites a team looks after (0.1 KB).
  ["${DIST}/assets/audit.js"]="${AUDIT_BUDGET_BYTES:-9600}"
  # Says how many are kept and which hold a key, and leads to host.js (0.6 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Offers to restore each of them, and a file (0.3 KB).
  # Says which backups the server made by itself at night, and downloads those whole (0.2 KB).
  # Says beside a backup that the pictures are not in it, or which are missing (0.3 KB).
  ["${DIST}/assets/backups.js"]="${BACKUPS_BUDGET_BYTES:-3520}"
  # The frame of every screen: the menu that is sorted by role and content, the tabs,
  # what waits, the page list with its previews, the activity, and the settings, which
  # used to load as a file of their own (6 KB).
  # What screens share about saved templates and template files (0.2 KB).
  # Says what became of a suggestion, with a way there (0.2 KB).
  # Previews ask for shared parts in the language of their page.
  # Hears at once what waits, and tells about releases (0.8 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Leads to the screen of the locations (0.2 KB).
  # The menu has the parts of the screen for all locations, and what waits there (0.9 KB).
  # Shares the names of screens, with the one for other sites.
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  # Puts posts before the authors that several kinds of content share (0.02 KB).
  # Its shared files know the way to the screen that puts a site on the internet (0.1 KB).
  ["${DIST}/assets/library.js"]="${LIBRARY_BUDGET_BYTES:-40000}"
  # The roles of the site, and the choice of the parts of it that somebody works on. Loads for owners
  # who look at the roles, and when somebody gets a role that asks where.
  # Names the part of the site that a role is for (0.4 KB).
  ["${DIST}/assets/ownRoles.js"]="${OWN_ROLES_BUDGET_BYTES:-9024}"
  # The AI key that an owner shares with the team: who may use it, how often, and who did.
  ["${DIST}/assets/teamKey.js"]="${TEAM_KEY_BUDGET_BYTES:-4224}"
  # Item templates in the library, and the dialog that starts one.
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  ["${DIST}/assets/templates.js"]="${TEMPLATES_BUDGET_BYTES:-13056}"
  # Pages that others can start from: the list of them, and saving one.
  ["${DIST}/assets/savedTemplates.js"]="${SAVED_TEMPLATES_BUDGET_BYTES:-12544}"
  # Templates as files: what is in one, its preview, and making one.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/templateFiles.js"]="${TEMPLATE_FILES_BUDGET_BYTES:-35520}"
  # The item an item template is shown with, and the pages a shared part stands on (0.6 KB). Shares the menu styles of bind.js.
  # Its menus can open beside what they are about (0.1 KB).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/templateBar.js"]="${TEMPLATE_BAR_BUDGET_BYTES:-25024}"
  # Includes reset links, the two-step sign-in policy, five roles, ending the sessions
  # of a member and the way to signInRules.js (0.7 KB for both), and the names of
  # colleagues who share a sign-in with somebody (0.2 KB).
  # Leads to host.js (0.1 KB).
  # Offers the roles of the site beside those that every site has, and says where a person works (1.5 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.2 KB).
  # Names the part of the site that somebody works on, and writes the name of a role as it is (0.6 KB).
  # Gives an editor the right to read messages (0.2 KB).
  ["${DIST}/assets/team.js"]="${TEAM_BUDGET_BYTES:-11200}"
  # Includes the pages chunk (see pages.js) and the way between screens by address.
  # The first screen also leads to an import, for people who move a site. The styles of
  # the workspace load with it (4 KB); they used to be in the initial CSS.
  # The page editor brings its menu and the drawings of the layouts (1 KB).
  # Shows the frame of the last visit until the server answers, and names the list of a first post that
  # goes into the menu (0.2 KB). Names four more starters (0.1 KB).
  # A new page can start from a saved template (0.1 KB).
  # Opens the review of what an app suggests (0.1 KB) and offers to draft a post with AI (0.3 KB).
  # Tells decisions about suggestions from edits (0.1 KB).
  # Asks for the language of a new site when the editor is not in English (0.4 KB).
  # Opens a release, and names the reviews that are due (0.2 KB).
  # Leads to the end date of a page that is online, and tells news apart from what waits (0.3 KB).
  # Offers the starter for a chain (0.1 KB).
  # Shares the menu that knows one brand with many websites (0.1 KB).
  # Its shared files grew a little (0.1 KB).
  # Says when only this computer has the site (0.1 KB).
  # New page offers five kinds more, each with its name and a drawing (0.2 KB).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/dashboard.js"]="${DASHBOARD_BUDGET_BYTES:-47488}"
  # Says when only this computer can open the site (0.1 KB).
  ["${DIST}/assets/live.js"]="${LIVE_BUDGET_BYTES:-19776}"
  # The two ways to visitors from a computer at home. Loads when somebody asks for them.
  ["${DIST}/assets/internet.js"]="${INTERNET_BUDGET_BYTES:-1216}"
  # Mostly text: seven answers of the address check, three apps, and why one stopped. The page that
  # asks for consent shares a chunk with it, for the words and the levels.
  # Names the tools of an app in the language of the editor, with what translates the answers of the server (1.2 KB).
  # The box to copy from is a chunk of its own now, which the API keys use too (0.4 KB).
  ["${DIST}/assets/connect.js"]="${CONNECT_BUDGET_BYTES:-10112}"
  # The keys of a site: the list, and making one with what it may do and where.
  # 672 bytes more for the address where the site's own front end shows drafts.
  ["${DIST}/assets/apiKeys.js"]="${API_KEYS_BUDGET_BYTES:-10112}"
  # The other installations a team looks after: how each of them is, who sees it, and one sign-in.
  # Loaded only by whoever opens that screen.
  ["${DIST}/assets/sites.js"]="${SITES_BUDGET_BYTES:-10624}"
  # What an owner lets in from other services: frames to place, and hosts for scripts.
  # Loaded only by whoever opens that screen. 64 bytes more: the repairs after the review of
  # wave 7 changed this screen on two branches, and together they are 23 bytes over.
  ["${DIST}/assets/outside.js"]="${OUTSIDE_BUDGET_BYTES:-4224}"
  # Explains a request that cannot be answered, a full list, and what the app has already.
  # Names the tools of an app in the language of the editor, with what translates the answers of the server (1.1 KB).
  # Its shared files grew a little.
  # Goes on by itself when another site of the list asks who this is (0.2 KB).
  ["${DIST}/assets/consent.js"]="${CONSENT_BUDGET_BYTES:-14464}"
  # Asks what old dates without a time are when the time zone changes (0.7 KB), and shows
  # the address of the editor, with a button that copies it.
  # Leads to host.js (0.1 KB).
  # Shares the list of languages with the first site (0.1 KB).
  # With the list of the other languages of the site (1.1 KB), and what tells the menu about them (1.4 KB, loaded already).
  # Tells the menu about other languages with a file that also hears what others do. The menu has loaded all of it already (1.1 KB).
  # Asks before pages of the site become pages in another language (0.5 KB).
  # Its shared files grew a little (0.1 KB).
  # Names each city of a time zone as its people write it (0.4 KB), and the search file went to extensions.js.
  ["${DIST}/assets/site.js"]="${SITE_BUDGET_BYTES:-15872}"
  # One's own number, hours, address and mail, for a site that is online.
  # Offers to publish the pages that wait for nothing but these details (0.3 KB).
  # Has a field for a mail address that the example has not got (0.1 KB).
  ["${DIST}/assets/details.js"]="${DETAILS_BUDGET_BYTES:-12480}"
  # Passkeys, sessions, password and two-step sign-in offer to end AI apps with other sessions, and say which
  # of them wait for two-step sign-in (0.6 KB, shared).
  ["${DIST}/assets/devices.js"]="${DEVICES_BUDGET_BYTES:-5440}"
  # Everywhere an account is signed in, and what becomes of AI apps and keys when a session
  # ends (0.6 KB, shared with devices.js, which this used to be a part of).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  ["${DIST}/assets/sessions.js"]="${SESSIONS_BUDGET_BYTES:-4928}"
  # The identity provider on the sign-in page, and in an account. Loads only where there is one.
  ["${DIST}/assets/sso.js"]="${SSO_BUDGET_BYTES:-4032}"
  ["${DIST}/assets/ssoAccount.js"]="${SSO_ACCOUNT_BUDGET_BYTES:-6848}"
  # What has to be said once after signing in: a new browser, or why a provider sent somebody back.
  # Also the line above every screen while the site is closed or somebody from support is here (0.5 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  ["${DIST}/assets/arrivals.js"]="${ARRIVALS_BUDGET_BYTES:-9088}"
  # The line at the bottom of the public demo: what to try, when the copy is deleted, and Install Gesso.
  # No editor of a real site loads it.
  # Shows the first price while the tip asks to change it (0.3 KB).
  ["${DIST}/assets/demo.js"]="${DEMO_BUDGET_BYTES:-1856}"
  # The line at the bottom of the public playground: how soon it resets, Install free, and Cloud.
  ["${DIST}/assets/playground.js"]="${PLAYGROUND_BUDGET_BYTES:-1280}"
  # How long sessions last and the settings of the identity provider, for owners,
  # with the people who were removed and what connects them with others.
  # Has the switch for links to a new password by mail (0.1 KB).
  # A group can give a role of the site, with the parts its people work on (0.8 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.2 KB).
  # Shares the names of the parts of a site with team.js (0.5 KB).
  ["${DIST}/assets/signInRules.js"]="${SIGN_IN_RULES_BUDGET_BYTES:-13184}"
  # Fields offer the names of the site first (0.6 KB). Says where text is hard to read, and what a
  # link or button changes while it is pointed at or focused. Has the block styles a block wears,
  # every moment and dark mode, each checked by the grammar of styles.json (3.3 KB). The other
  # settings are in designMore.js.
  # Works out sums in its fields, and gives a value to every selected block (0.5 KB).
  # Applies one change to every selected block, whatever each can take, and calls the values of CSS by
  # their words in every language (1.2 KB). The grammar of styles (1.2 KB) is no part of the first load any more.
  # Opens the rules for locations, which are in locationRules.js, once they are on (0.1 KB).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/design.js"]="${DESIGN_BUDGET_BYTES:-28864}"
  # All settings of a block or a style: gradients, shadows, filters, position, movement, a picture
  # behind it, and a block style made from a block. Loads when somebody opens them.
  # Says which moments a kind of block has, with the words and the grammar design.js brings (3.2 KB, shared).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.0 KB).
  ["${DIST}/assets/designMore.js"]="${DESIGN_MORE_BUDGET_BYTES:-60800}"
  # What the blocks of a page need in dark mode, as dark.rs works it out for visitors.
  # Buttons and drawings in the colors of the theme, as visitors get them (0.1 KB).
  # Also turns the sides of a page around that is read from right to left (0.4 KB).
  ["${DIST}/assets/night.js"]="${NIGHT_BUDGET_BYTES:-2432}"
  # Says at the field when an address cannot be embedded, and what each part of a
  # block shows, and links to files of the library. Its text field can be typed in
  # before the writing editor has loaded. The rules for connecting parts to fields
  # (6.6 KB with their styles) are shared with bind.js and listFields.js; a browser
  # loads them once. The fields come from the registry of blocks (1.5 KB), which says what each one holds.
  # The registry of blocks has block styles and the switch between light and dark (0.2 KB).
  # Says the fields a shared part gives a name to, and the same sums (0.6 KB).
  # Keeps that name when the address changes, and names the contents of one section (0.1 KB).
  # Has the button that asks the AI (0.3 KB).
  # The names of the new blocks and the button of the AI in one build (0.2 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.5 KB).
  ["${DIST}/assets/contentFields.js"]="${CONTENT_FIELDS_BUDGET_BYTES:-55680}"
  # The menu of fields, on the canvas and in the panel. Loads when it opens.
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/bind.js"]="${BIND_BUDGET_BYTES:-23104}"
  # Layouts, order, filters and pages of a list. Loads when a list is selected.
  # Names an entry in the language of the editor (0.1 KB).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/listFields.js"]="${LIST_FIELDS_BUDGET_BYTES:-26368}"
  ["${DIST}/assets/inspector.js"]="${INSPECTOR_BUDGET_BYTES:-1216}"
  # Every section of a page by its first words, or by what is in it, and what repeats in it (0.3 KB).
  # The list of the page reads like a table of contents, one part open at a time (0.7 KB).
  # Keeps the lines of one entry together, with tools for all of it (0.4 KB).
  # Knows ten more kinds of blocks, and counts the entries of the new sections (0.5 KB).
  # Counts every group of a section, and knows the lines of a table (0.4 KB).
  # Knows the names of blocks from add-ons and the places of locations, and how many of them have something there (1.6 KB, half of it shared).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  ["${DIST}/assets/quick.js"]="${QUICK_BUDGET_BYTES:-22592}"
  # Includes the list of what formatted text may hold, which cleans text edited on the canvas,
  # and the ready-made sections (1 KB).
  # With 32 kinds of blocks and what each starts with.
  # Finds the column of a section that a new block belongs in (0.4 KB).
  # Lists, quotes, tables, tabs and six more kinds, with what each starts with (1 KB).
  # Asks for the design of the site, to offer the switch between light and dark only where there is dark mode (0.3 KB).
  # Removes and moves several blocks, and searches what to add (0.2 KB).
  # Weighed with what the other work on the editor added to the parts it shares (0.8 KB).
  # With the block that leads to the other languages.
  # Offers the blocks of add-ons too, and asks for them when the list opens (0.3 KB).
  # Its shared files grew with the joining of paragraphs (0.1 KB).
  # Its shared files know the way to the screen that puts a site on the internet (0.1 KB).
  ["${DIST}/assets/edit.js"]="${EDIT_BUDGET_BYTES:-44864}"
  ["${DIST}/assets/move.js"]="${MOVE_BUDGET_BYTES:-1472}"
  # Undo, the save queue, its status and conflict panel, and presence. Loads with every page.
  # The queue also keeps items, and goes on with the others when one edit is refused.
  # Takes a restored version back on the server, with its title and settings, and says when that is refused (0.2 KB).
  # Changes where a telephone or mail link leads along with the number people read (1 KB).
  # Brings the grammar of styles, which every edit is checked against (1.1 KB). It left the first load.
  # One connection that tells what others do, instead of asking every few seconds (0.4 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Joins the paragraphs of two people and says who writes where (1.2 KB, most of it shared).
  # Somebody else decided against the words of this person: says so, and brings them back. Loads once changes
  # of somebody else came in.
  ["${DIST}/assets/lost.js"]="${LOST_BUDGET_BYTES:-960}"
  # Its shared files know the way to the screen that puts a site on the internet (0.1 KB).
  ["${DIST}/assets/saves.js"]="${SAVES_BUDGET_BYTES:-57920}"
  # Asks what bindings show, holds the first paint until it is known, opens the menu of fields, and
  # answers what the text that is written on the canvas needs from outside its sandbox: links to
  # pages, items and files, with the styles of that list. Reads the shared parts of a page (1.3 KB).
  # Passes on what the tools at a block ask for, and says where a block is (0.3 KB).
  # Tells the page which moment or mode to show (0.2 KB).
  # Has the zoom, a width of the page that is dragged, several selected blocks, and the keys of the canvas in the panels (1.2 KB).
  # Leaves out pictures of other sites in a draft that nobody has read, and offers to load them (0.2 KB).
  # Its shared files know the way to the screen that puts a site on the internet (0.1 KB).
  ["${DIST}/assets/canvas.js"]="${CANVAS_BUDGET_BYTES:-28096}"
  # Tools at a block, one more of it, dragging, the keyboard and the clipboard. Loads in the
  # sandbox of the canvas once somebody who may edit opens a page, so it brings the colours of the
  # editor (2 KB) and the registry of blocks (1.5 KB) with it.
  # Finds a free place for "Add another price" below the last one, and lets Tab leave the page (0.6 KB).
  # Finds a place for its tools where they cover neither the page nor each other (0.6 KB).
  # Has tools for a whole entry, such as a price, and the way there from its words (0.4 KB).
  # Weighs the free places, so that no tool lies over a text, a price, the menu or another button (0.5 KB).
  # Knows ten more kinds of blocks (0.3 KB), and the switch between light and dark (0.1 KB).
  # Has the bar of Build with a menu, the bar of several blocks, the keys, "/", and a place along the lower edge of a phone (1.8 KB). What needs a pointer in Build is in craft.js.
  # Has a tool that asks the AI about a text (0.1 KB).
  # Has tools for the line around a cell, and offers one more line once on a phone (0.1 KB).
  # Selected words in plain text have the tools for bold, italic and a link, also on a phone (0.9 KB).
  # Finds the blocks and the words of a page once for all of its tools (0.1 KB).
  ["${DIST}/assets/hands.js"]="${HANDS_BUDGET_BYTES:-17472}"
  # Copies, moves, removes, pastes and adds, with the sheet of blocks and sections, uploads and
  # the question for the description of a picture. Loads with the first of these. Most of it is
  # shared with edit.js, media.js, bind.js and contentFields.js, which a browser loads once.
  # What a writer pastes keeps its words and takes the look of the place, by the registry (0.7 KB).
  # Marks what it added and brings it into view (0.4 KB).
  # Copies a whole entry, and finds the column of a section that a new block belongs in (0.4 KB).
  # Offers lists, quotes, tables, tabs and six more kinds of blocks (1 KB).
  # Pastes and moves several blocks, copies looks, adds above or in place of a block, and says what was done (1.8 KB).
  # Keeps the name a map, a film or a calendar was chosen by, and Tab in a table (0.1 KB).
  # Puts another version of a text in its place, when somebody asks the AI for one (0.4 KB).
  # What it needs from the AI and what it needs from the design meet here for the first time (0.1 KB).
  # Keeps the lines of a table equally long, whatever is moved, copied or taken out (0.4 KB).
  # Offers the blocks of add-ons too, and asks for them when the list opens (0.3 KB).
  # Names what the panel does to an approved draft (0.02 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.4 KB).
  ["${DIST}/assets/act.js"]="${ACT_BUDGET_BYTES:-59776}"
  # What Build adds in the sandbox of the canvas: a frame around several blocks, handles for spaces, columns and
  # widths with their snapping, "+" between blocks and rulers. Never loads in Edit or without the design permission.
  # 6.4 KB are its own, the rest is shared with hands.js.
  # Keeps the cells of a table in their lines when somebody drags them (0.2 KB).
  ["${DIST}/assets/craft.js"]="${CRAFT_BUDGET_BYTES:-6464}"
  # The strip below the canvas of Build: where the block is, its width, the zoom and the width of the page.
  # 2 KB are its own, the rest is there already with the canvas and the panels.
  # Names an entry in the language of the editor (0.2 KB).
  ["${DIST}/assets/bench.js"]="${BENCH_BUDGET_BYTES:-3072}"
  # Every action with its key, for the menu of a block, the search and the sheet of keys. Loads with the first of them.
  # 7 KB are its own, the rest is shared with act.js.
  # It also says which moments a kind of block has, and shares the grammar of styles (3 KB), which is no part of the first load any more.
  # Says in the menu what a tool does with the line of a table (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (1.0 KB).
  ["${DIST}/assets/actions.js"]="${ACTIONS_BUDGET_BYTES:-65024}"
  # Asks for the address of a link in plain text with the chooser of the writing editor, in place of the prompt of the browser (7.6 KB, all but 0.7 KB shared with it).
  ["${DIST}/assets/asks.js"]="${ASKS_BUDGET_BYTES:-39488}"
  # The writing editor: ProseMirror, its menus and the paste cleaner, and links to
  # pages, items and files. Films, recordings and files have a form of their own in it
  # (2 KB: how they are read, written, drawn and pasted). Loads with the first rich text field.
  # On the canvas it comes once more, with its styles: the sandbox shares nothing with the page around it.
  # Measures how many tools have room, and lists the others behind the three dots (0.4 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.2 KB).
  # Shares the names of screens, with the one for other sites.
  # Writes galleries, callouts, text that folds out and buttons (4.4 KB), and keeps the paragraphs of two people apart (1.6 KB, shared).
  # Keeps the tools of a gallery below its caption, and is reached by the keyboard when it scrolls (0.1 KB, and 0.1 KB shared).
  ["${DIST}/assets/richtext.js"]="${RICHTEXT_BUDGET_BYTES:-155456}"
  # The row of tools is the same one, so it grew with it (0.3 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.2 KB).
  # Writes galleries, callouts, text that folds out and buttons too (4 KB).
  # Looks at all rows of tools at once (0.1 KB).
  ["${DIST}/assets/write.js"]="${WRITE_BUDGET_BYTES:-133952}"
  # Turns pasted Markdown into HTML. Loads when Markdown is pasted.
  ["${DIST}/assets/markdown.js"]="${MARKDOWN_BUDGET_BYTES:-20544}"
  # Every kind of file, a queue of uploads with their progress, and dropping
  # files on it. Shares its uploads with the writing editor.
  # Opens one file by its address, which search leads to (0.3 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/media.js"]="${MEDIA_BUDGET_BYTES:-38144}"
  # One file: players, names, captions and where it is used. Loads when a file is opened.
  # Says when the site has no room for another file. Counts the names of all screens, one more of them.
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/mediaDetails.js"]="${MEDIA_DETAILS_BUDGET_BYTES:-34688}"
  # Also asks for a link by mail (0.3 KB).
  # A site that moves here from another server, on the first screen, and the door for somebody from support.
  # Shares the upload with restore.js, in a file of its own, and says that it takes any backup (0.3 KB).
  # Names the pictures that a backup lacks (0.2 KB).
  ["${DIST}/assets/arrive.js"]="${ARRIVE_BUDGET_BYTES:-10944}"
  # What only an owner needs who also looks after the server: closing the site, support, how long the audit log
  # goes back, a backup for another server and deleting everything. Loads where one of them is shown.
  # 4.5 KB are its own, the rest is shared with the log, the backups and the forms of Settings. The log says
  # more about suggestions and names their places (0.7 KB).
  # The log that it shares names keys, releases, roles, languages and add-ons (0.5 KB).
  # Shares the names of all events, those of locations and a brand network too (0.4 KB).
  # Shares the question for the password with restore.js, in a file of its own (0.2 KB).
  # Whether there is a newer Gesso, and the switch for that (0.7 KB).
  # All content as Markdown and JSON to take along (0.2 KB).
  # The same names for what came from another installation and for preview addresses.
  # Shares the names of all events, those of other sites too (0.1 KB).
  # The backups of the night: how many, their space, their switch, deleting them, and what to do when the newest
  # is old (1.0 KB).
  # Says when the backups of the night lack the pictures (0.1 KB).
  ["${DIST}/assets/host.js"]="${HOST_BUDGET_BYTES:-18880}"
  # What is in a backup, and putting it in place of the site. Loads when an owner chooses one.
  # Shares the styles of host.js, which know the look for a newer Gesso too (24 bytes).
  # Names the messages of visitors that go, and the pictures that are missing (0.2 KB).
  # Names the pictures that a backup lacks, or says that those here stay (0.1 KB).
  ["${DIST}/assets/restore.js"]="${RESTORE_BUDGET_BYTES:-8512}"
  ["${DIST}/assets/password.js"]="${PASSWORD_BUDGET_BYTES:-10240}"
  # Publishing asks for approval or a reason, and says when the draft changed. A new page can be
  # drafted by the AI (0.3 KB).
  # With the entry for the languages of a page in its menu.
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Leads to the end date and the release of a page that is online (0.3 KB).
  # Shares the parts that know what head office keeps the same (0.1 KB).
  # New page offers five kinds more (0.1 KB).
  # Its shared files know the way to the screen that puts a site on the internet (0.1 KB).
  ["${DIST}/assets/pages.js"]="${PAGES_BUDGET_BYTES:-29440}"
  # Renaming a page, a new address, and the choice of the home page.
  # Shares how a page is made with the first site, which sends its language (0.1 KB).
  ["${DIST}/assets/pageAddress.js"]="${PAGE_ADDRESS_BUDGET_BYTES:-2240}"
  # Several pages at once: what there is to look at in each, publish, unpublish and the trash. Loads with
  # "Choose several" in the list of pages and with "Publish all translated pages".
  # Names the chosen pages that are not in the list, and why, with styles of its own (0.6 KB, half of it from the first load of the workspace).
  ["${DIST}/assets/manyPages.js"]="${MANY_PAGES_BUDGET_BYTES:-34240}"
  # Pages in the trash: restore, delete forever, and the way there.
  ["${DIST}/assets/trash.js"]="${TRASH_BUDGET_BYTES:-1792}"
  # Everything that a suggestion of the built-in AI changes, each with what is there now, and the marks for
  # the page. Loads with the first suggestion. Shares all but 0.4 KB with the review and the history.
  # Knows with the review whether taking back reaches visitors (0.1 KB).
  # Says of a list that it shows the items next to the one on the page (0.1 KB).
  # Names what the panel does to an approved draft (0.02 KB).
  # What it shares with the page and post editors joins the paragraphs of two people and follows a review (0.9 KB).
  ["${DIST}/assets/compared.js"]="${COMPARED_BUDGET_BYTES:-46848}"
  # What a page's draft changes, block by block, for the people who review it.
  # With what a shared part leaves to its pages (0.2 KB, also in itemPanels).
  # Names what several kinds of blocks and block styles are called (0.1 KB).
  # Says of which entry a price is, and shows styles by their name and colors as a color (2 KB, shared with the history).
  # Compares with what was approved last as well (0.1 KB).
  # Says of a list that it shows the items next to the one on the page (0.1 KB).
  # Compares with what the person saw last in a second round (0.7 KB).
  ["${DIST}/assets/changes.js"]="${CHANGES_BUDGET_BYTES:-10816}"
  # Settings per host, what each host shows now, and the address question.
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Says what forms, visits and the preview need, and is where the way without a server leads (0.2 KB).
  ["${DIST}/assets/deploy.js"]="${DEPLOY_BUDGET_BYTES:-3904}"
  # Includes the code step, reset links, required two-step enrolment, and the
  # brush beside the form with its still picture (2.8 KB, see brushPanel.js), and
  # room for the identity provider (0.3 KB; what it shows is in sso.js).
  # An invitation says who invites to which site, and when it is over (0.4 KB).
  # Offers the language that the browser asks for (0.3 KB).
  # Leads to arrive.js, to a link by mail and to a visit of support (0.2 KB).
  ["${DIST}/assets/signin.js"]="${SIGNIN_BUDGET_BYTES:-14208}"
  # The still picture of a site's brush, for the sign-in page and the first site.
  ["${DIST}/assets/brushPanel.js"]="${BRUSH_PANEL_BUDGET_BYTES:-2880}"
  # The brush in motion, 2 KB of it the shape that signin.js has already. Lifting the
  # brush on its way to the pointer and at sharp turns, paint that reaches its tip and
  # a brush nothing shines through took 0.15 KB. Decoration: it should not grow further.
  ["${DIST}/assets/brush.js"]="${BRUSH_BUDGET_BYTES:-6016}"
  ["${DIST}/assets/twofactor.js"]="${TWOFACTOR_BUDGET_BYTES:-4416}"
  # Says in words what each block shows from a collection (0.5 KB, also in changes.js).
  # The history of the menu, header, footer and colours, with the list that pages have.
  # Any two can be compared (0.7 KB, shared).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  ["${DIST}/assets/lookHistory.js"]="${LOOK_HISTORY_BUDGET_BYTES:-17472}"
  # Asked once of a site from before it had a time zone. Asks what an old date without a time is (0.7 KB).
  ["${DIST}/assets/zoneOffer.js"]="${ZONE_OFFER_BUDGET_BYTES:-1408}"
  # Says in one line what changed in each version (2.8 KB, shared with items).
  # Any two can be compared, side by side too, and single blocks put back (1.7 KB).
  # The marks in both of two states come with a file of their own, shared with changes.js (0.9 KB for the way there).
  # Says states, dark mode, block styles and each look of a shared part (0.6 KB).
  # Leads to the suggestion that was kept, and says how the live version comes back (0.4 KB).
  # What it shares with other screens knows languages, releases, roles and add-ons together (0.1 KB).
  # Says of a list that it shows the items next to the one on the page (0.1 KB).
  ["${DIST}/assets/versions.js"]="${VERSIONS_BUDGET_BYTES:-24448}"
  ["${DIST}/assets/bothSides.js"]="${BOTH_SIDES_BUDGET_BYTES:-14016}"
)

if [[ ! -f "$INDEX" ]]; then
  echo "editor/dist/index.html is missing; run 'npm run build' in editor/ first" >&2
  exit 1
fi

# TypeScript in the output means an on-demand entry was resolved to its source.
if source_files="$(find "$DIST" -name '*.ts' -o -name '*.tsx')" && [[ -n "$source_files" ]]; then
  echo "editor/dist has source files a browser cannot run:" >&2
  echo "$source_files" >&2
  exit 1
fi

# A stylesheet nobody links means a screen without its styles.
for f in "${DIST}"/assets/*.css; do
  if ! grep -qF "/assets/$(basename "$f")" "$INDEX" "${DIST}"/assets/*.js; then
    echo "${f#"$ROOT"/} is built but nothing loads it" >&2
    exit 1
  fi
done

# Map a URL found in a file to a path under dist (the app is served at /editor/).
to_path() { # <url> <dir of the referencing file>
  local url="${1%%[?#]*}"
  case "$url" in
    /editor/*) echo "${DIST}/${url#/editor/}" ;;
    /*) echo "${DIST}${url}" ;;
    http:* | https:* | //*) return 1 ;;
    *) realpath "$2/$url" ;;
  esac
}

# Files named by index.html: script src + modulepreload href.
mapfile -t html_refs < <(
  { grep -oE '<script[^>]*>' "$INDEX" | grep -oE 'src="[^"]+"' || true
    grep -oE '<link[^>]*>' "$INDEX" | grep 'modulepreload' | grep -oE 'href="[^"]+"' || true
  } | sed -E 's/^(src|href)="//; s/"$//'
)

declare -A seen=()
queue=()
for ref in "${html_refs[@]}"; do
  p="$(to_path "$ref" "$DIST")" || continue
  [[ "$p" == *.js ]] || continue
  queue+=("$p")
done

# Follow static imports (`from"./x.js"`, `import"./x.js"`), not import().
while ((${#queue[@]})); do
  f="${queue[0]}"
  queue=("${queue[@]:1}")
  [[ -n "${seen[$f]:-}" ]] && continue
  if [[ ! -f "$f" ]]; then
    echo "index.html references ${f#"$ROOT"/} but it does not exist" >&2
    exit 1
  fi
  seen[$f]=1
  while IFS= read -r spec; do
    [[ -n "$spec" ]] || continue
    queue+=("$(realpath "$(dirname "$f")/$spec")")
  done < <(grep -oE '(from|import) ?"\.{1,2}/[^"]+\.js"' "$f" | sed -E 's/^(from|import) ?"//; s/"$//' || true)
done

if ((${#seen[@]} == 0)); then
  echo "no JS files found for editor/dist/index.html" >&2
  exit 1
fi
for entry in "${!ON_DEMAND[@]}"; do
  if [[ -n "${seen[$entry]:-}" ]]; then
    echo "${entry#"$ROOT"/} is loaded up front; it must stay a separate on-demand entry" >&2
    exit 1
  fi
done

status=0

# Fail on any runtime load of a dist asset that is not an ON_DEMAND entry (see header).
call_re='(^|[^A-Za-z0-9_$.])import[[:space:]]*\('
# BSD regex does not support backreferences in extended expressions.
lit_re="^([\"'\`])([^\"'\`\$]+)([\"'\`])\$"
for f in "${!seen[@]}"; do
  rel="${f#"$ROOT"/}"
  n_all="$(grep -oE "$call_re" "$f" | wc -l || true)"
  n_ok=0
  while IFS= read -r call; do
    [[ -n "$call" ]] || continue
    n_ok=$((n_ok + 1))
    arg="${call#*(}"
    arg="${arg%)}"
    arg="${arg//[[:space:]]/}"
    if [[ "$arg" =~ $lit_re ]] && [[ "${BASH_REMATCH[1]}" == "${BASH_REMATCH[3]}" ]]; then
      spec="${BASH_REMATCH[2]}"
      target="$(to_path "$spec" "$(dirname "$f")" || true)"
      [[ -n "$target" && -n "${ON_DEMAND[$target]:-}" ]] && continue
      echo "${rel} loads ${spec} at runtime; only the ON_DEMAND entries may be loaded on demand" >&2
    else
      echo "${rel} has a dynamic import with a non-literal specifier: import(${arg})" >&2
    fi
    status=1
  done < <(grep -oE "${call_re}[^()]*\)" "$f" | sed -E 's/^[^i]*//' || true)
  if ((n_ok != n_all)); then
    echo "${rel} has an import( call this check cannot parse" >&2
    status=1
  fi
  if grep -qE 'import\.meta\.url|__vitePreload|__vite__mapDeps' "$f"; then
    echo "${rel} uses import.meta.url or the Vite preload helper, which load assets at runtime" >&2
    status=1
  fi
done

total=0
echo "gzip -9 sizes (initial load):"
while IFS= read -r f; do
  size="$(gzip -c -9 "$f" | wc -c)"
  printf '  %8d  %s\n' "$size" "${f#"$ROOT"/}"
  total=$((total + size))
done < <(printf '%s\n' "${!seen[@]}" | sort)
printf '  %8d  total initial gzipped JS (budget %d)\n' "$total" "$MAX_BYTES"

if ((total > MAX_BYTES)); then
  echo "editor initial JS is ${total} bytes gzipped; budget is ${MAX_BYTES}" >&2
  status=1
fi

declare -A css_seen=()
mapfile -t css_refs < <(
  grep -oE '<link[^>]*>' "$INDEX" | grep -i 'rel="stylesheet"' | grep -oE 'href="[^"]+"' \
    | sed -E 's/^href="//; s/"$//' || true
)
for ref in "${css_refs[@]}"; do
  p="$(to_path "$ref" "$DIST")" || continue
  [[ "$p" == *.css ]] || continue
  css_seen["$p"]=1
done
for f in "${!seen[@]}"; do
  while IFS= read -r spec; do
    [[ -n "$spec" ]] || continue
    p="$(realpath "$(dirname "$f")/$spec")"
    [[ "$p" == *.css && -f "$p" ]] || continue
    css_seen["$p"]=1
  done < <(grep -oE '(from|import) ?"\.{1,2}/[^"]+\.css"' "$f" | sed -E 's/^(from|import) ?"//; s/"$//' || true)
done

css_total=0
echo "gzip -9 sizes (initial CSS):"
if ((${#css_seen[@]})); then
  while IFS= read -r f; do
    [[ -f "$f" ]] || { echo "${f#"$ROOT"/} is missing" >&2; exit 1; }
    size="$(gzip -c -9 "$f" | wc -c)"
    printf '  %8d  %s\n' "$size" "${f#"$ROOT"/}"
    css_total=$((css_total + size))
  done < <(printf '%s\n' "${!css_seen[@]}" | sort)
fi
printf '  %8d  total initial gzipped CSS (budget %d)\n' "$css_total" "$MAX_CSS_BYTES"
if ((css_total > MAX_CSS_BYTES)); then
  echo "editor initial CSS is ${css_total} bytes gzipped; budget is ${MAX_CSS_BYTES}" >&2
  status=1
fi

# Shared code comes in a few files (SHARED in editor/vite.config.ts), because every file costs a
# part of a round trip. Whoever signed in has one of two sets of them before anything else opens:
# that of the workspace, or that of the page editor. Each set has a budget of its own, and what is
# opened from there counts without the files that are in both. What opens elsewhere, before
# somebody signed in or in the sandbox of the canvas, counts everything.
WORKSPACE=(dashboard library live)
PAGE=(pages canvas edit move saves live)
ELSEWHERE=" ${WORKSPACE[*]} ${PAGE[*]} signin password sso arrivals arrive consent brushPanel brush demo playground metrics search finder hands write "

# gather NAME FILE...: into the array NAME, these files and what they import, without the initial load.
gather() {
  local -n into="$1"
  shift
  local queue=("$@") f spec
  while ((${#queue[@]})); do
    f="${queue[0]}"
    queue=("${queue[@]:1}")
    [[ -n "${into[$f]:-}" || -n "${seen[$f]:-}" ]] && continue
    if [[ ! -f "$f" ]]; then
      echo "${f#"$ROOT"/} is imported but it does not exist" >&2
      exit 1
    fi
    into[$f]=1
    while IFS= read -r spec; do
      [[ -n "$spec" ]] || continue
      queue+=("$(realpath "$(dirname "$f")/$spec")")
    done < <(grep -oE '(from|import) ?"\.{1,2}/[^"]+\.js"' "$f" | sed -E 's/^(from|import) ?"//; s/"$//' || true)
  done
}
# weigh NAME: the files of that array with the styles they link, in bytes.
weigh() {
  local -n files="$1"
  local -A sheets=()
  local size=0 f css
  for f in "${!files[@]}"; do
    size=$((size + $(gzip -c -9 "$f" | wc -c)))
    while IFS= read -r css; do
      [[ -n "$css" ]] && sheets[$css]=1
    done < <(grep -oE '/assets/[A-Za-z0-9_.-]+\.css"' "$f" | sed -E 's|^/assets/||; s/"$//' || true)
  done
  for css in "${!sheets[@]}"; do size=$((size + $(gzip -c -9 "${DIST}/assets/${css}" | wc -c))); done
  echo "$size"
}
declare -A workspace=() page=()
of() { local name; for name in "$@"; do echo "${DIST}/assets/${name}.js"; done; }
mapfile -t start < <(of "${WORKSPACE[@]}")
gather workspace "${start[@]}"
mapfile -t start < <(of "${PAGE[@]}")
gather page "${start[@]}"
# Both have New page, which offers five kinds more, each with its name and a drawing (0.2 KB).
# 128 bytes more for the line of the menu that leads to other sites, which nobody sees who has none, and in the
# page for what an owner let in from other services, in the list of blocks to add.
# 64 bytes more in the page for the way to the screen that puts a site on the internet, and 128 for asking
# somebody to approve what has no draft.
for set in "workspace ${WORKSPACE_BUDGET_BYTES:-64704}" "page ${PAGE_BUDGET_BYTES:-76544}"; do
  read -r name budget <<<"$set"
  size="$(weigh "$name")"
  printf '  %8d  all of the %s before anything opens there (budget %d)\n' "$size" "$name" "$budget"
  if ((size > budget + ROOM)); then
    echo "the files of the ${name} are ${size} bytes gzipped; budget is ${budget}" >&2
    status=1
  fi
done

# Each on-demand entry: itself plus static imports that were not there.
for entry in $(printf '%s\n' "${!ON_DEMAND[@]}" | sort); do
  rel="${entry#"$ROOT"/}"
  budget="${ON_DEMAND[$entry]}"
  if [[ ! -f "$entry" ]]; then
    echo "${rel} is missing" >&2
    exit 1
  fi
  declare -A own=()
  gather own "$entry"
  if [[ "$ELSEWHERE" != *" $(basename "$entry" .js) "* ]]; then
    for f in "${!own[@]}"; do
      [[ -n "${workspace[$f]:-}" && -n "${page[$f]:-}" ]] && unset "own[$f]"
    done
  fi
  size="$(weigh own)"
  unset own
  printf '  %8d  %s (loaded on demand; budget %d)\n' "$size" "${rel#editor/dist/}" "$budget"
  if ((size > budget + ROOM)); then
    echo "${rel} is ${size} bytes gzipped (with its own chunks); budget is ${budget}" >&2
    status=1
  fi
done

# The sandboxed document each canvas and page preview opens. It draws the page
# the way gesso-render publishes it, rich text with its styles included, and
# carries its own style and script. It also marks what is bound, hidden or
# repeated, has the button that opens the menu of fields, and keeps the text
# that is being written in step with the undo history of the page. What plugins
# write stands where visitors get it, below a row that holds the first heading.
# Films, recordings and files in a text look the way they are published (0.4 KB).
# Says which part of the page visitors do not get while a list has nothing (0.2 KB).
# Draws shared parts in place, and what links and buttons look like under the pointer (0.4 KB).
# Shows what waits for its words, makes one more line with Enter, and lets the tools of hands.js
# see the page (0.7 KB). The 12 plain blocks as visitors get them, texts that fold out, icons, forms
# and galleries among them, and new words that take the place of sample words (0.6 KB).
# The styles of ten more kinds, and the tags that a list, a quote, a table and tabs give to what is in them (0.6 KB).
CANVAS_DOC="${DIST}/canvas.html"
# Reads the whole grammar of styles, draws block styles, a chosen moment, dark mode and the switch
# for it, and checks filters, gradients and movements as the server does (1 KB).
MAX_CANVAS_BYTES="${CANVAS_DOC_BUDGET_BYTES:-18432}"
if [[ ! -f "$CANVAS_DOC" ]]; then
  echo "editor/dist/canvas.html is missing" >&2
  exit 1
fi
size="$(gzip -c -9 "$CANVAS_DOC" | wc -c)"
printf '  %8d  canvas.html (loaded by the canvas; budget %d)\n' "$size" "$MAX_CANVAS_BYTES"
if ((size > MAX_CANVAS_BYTES)); then
  echo "canvas.html is ${size} bytes gzipped; budget is ${MAX_CANVAS_BYTES}" >&2
  status=1
fi

# The other languages. Their texts are longer, and accents take room, so the canvas has 0.5 KB more than in English.
echo "gzip -9 sizes (other languages):"
node "${ROOT}/editor/scripts/languages.mjs" --check || status=1

exit "$status"
