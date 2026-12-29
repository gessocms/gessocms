+++
title = "Translate a page"
description = "Write the text in another language beside the original. Gesso tells you when the original changes."
weight = 20
[extra]
picture = "The original text and its translation side by side"
caption = "Each field says which text it belongs to."
group = "Publishing"
+++

The site needs a second language first. An owner adds it under **Settings**, then **Site** and **Other languages**.

1. **Choose Pages, then Languages**
   The list says where each translation stands.
2. **Choose Translate beside a page**
3. **Write the texts**

<!-- picture -->

4. **Choose Save as a draft**
   The translation is a page of its own. Open it and publish it like any other.

## What the list says

| It says | It means |
| --- | --- |
| Not translated | There is no copy in this language. |
| 3 of 12 texts to translate | There is one, and some of it still says what the original says. |
| 2 texts changed | The original was changed after somebody translated it. The old words are still there. |
| Not everything is in it | The original has pictures, a button or other blocks that the translation does not have. |
| Translated | Every text has its own words. |

**Translate** opens the original beside its translation, text by text. The first **Save as a draft** makes the copy: a page of its own with the blocks, pictures and design of the original, which you publish as any other. An empty text shows what the original says. The words that stand for an empty list are in it too, and those of blocks from add-ons. **Still right** is for a text whose original changed while the translation still fits. **Start with the original** fills an empty text with the original and all its pictures, buttons and other blocks, so that only the words are left to change. Until you change them, it does not count as translated. If a text lacks some of these blocks, it says which, and **Add from the original** puts them where the original has them. When the original gets other sections, or a new look, **Take over the layout** brings them over and keeps the texts. The same list is in the "…" menu of an open page or item.

With your own [key for AI](@/write/ai-help.md), **Suggest texts with AI**, with their number, fills in what is not translated or not current. The suggestions stand in the fields until you save them, and can be changed there.

## Publish the translated pages together

While there are translated pages that visitors do not see as they are now, the list of pages has the button **Publish all translated pages**. It shows each page with what there is to look at. Pages with texts that nobody has translated yet are not chosen until you choose them. Each page needs the same rights and the same review as when it goes online alone.

## What else to translate

The other parts of the site are in the same list:

- **Content types.** A list of posts shows those of the language of the page it is on. Items keep their fields, dates and references, and a reference leads to the item in the same language when there is one.
- **Shared parts and layouts.** A translated page takes the shared part and the layout in its language, or the original while there is no other.
- **Menu and footer.** The menu follows the main one, with the title of each translated page. Pages without a translation are left out. A translation can go online before its original, and its menu leads to it then. A language can have a menu of its own instead. The texts of the footer and of the button in the header are here too.
- **Links.** A button or a link on a translated page leads to the translation of its destination while that is online, and to the original until then. **Languages** on the page leads to the original.
- **Forms.** Title, labels and choices in the words of the visitor. The button and what the form answers are in their language by themselves, as far as Gesso has it. Messages still reach you with the labels of the original form.

## Let visitors change the language

When the first translation goes online, the publish panel offers **Links to the other languages**, which puts them into the header of every page. To let visitors change the language later, turn on **Links to the other languages** under **Design → Menu and footer**, or put the block **Languages** on a page. Each link leads to the same page in that language, or to its home page while the page has no translation. Nobody is sent anywhere by their browser or their address.

Before a translation goes online, the publish panel names the blocks that only the original has, and leads to both side by side.

## If it went wrong

- **The page looks different from the original?** The original got other sections. **Take over the layout** brings them over and keeps your texts.
- **A page is missing in the menu of the other language?** It is not translated or not published yet.
- **A language cannot be removed?** Something is still translated into it. Move those pages and posts to the trash first.

## Good to know

An owner adds them under **Settings → Site → Other languages**. Each gets a folder in front of its addresses, such as `/pt-br/`, and the addresses of the main language stay as they are. While a site has one language, nothing of this is on any screen or in any file. If a page is at such an address already, for example a page about IT services at `/it/`, Gesso names it and asks first: it would count as a page in that language, and visitors and search engines are told so.

For search engines, every version of a page names the others with `hreflang`, and `sitemap.xml` becomes a list with one file for each language. Each language has its own feeds and search file (`/pt-br/search.json`). Pages in a language written from right to left get `dir="rtl"`, and left and right change places in their design: spaces, borders, alignment and corners.

A language can be removed again once nothing is left in it that was translated: move those pages and items to the trash first. Pages that only have its folder in their address can stay. Gesso asks, because they count as pages in the main language then.
