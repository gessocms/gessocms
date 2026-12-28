+++
title = "Move from Strapi"
description = "Read the entries over the API of Strapi 4 or 5, make a list from them, and import it."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave Strapi online until you are done. Gesso fetches the pictures from there.

1. **Get the entries of one kind**
   `articles` is the plural name of the collection type. It must be readable: allow `find` for **Public** under **Settings**, **Roles**, or send a token.

<!-- not run: it needs a site in Strapi -->
```sh
curl -sS -g 'https://cms.example.com/api/articles?populate=*&pagination[pageSize]=100' > strapi.json
```

   The file looks like this, with many more lines:

<!-- file: strapi.json -->
```json
{
  "data": [
    {
      "id": 1,
      "documentId": "znrlzntu9ei5onjvwfaalu2v",
      "title": "Why we like oak",
      "slug": "why-oak",
      "publishedAt": "2024-03-06T09:00:00.000Z",
      "body": [
        { "type": "heading", "level": 2, "children": [{ "type": "text", "text": "It lasts" }] },
        {
          "type": "paragraph",
          "children": [
            { "type": "text", "text": "Oak is " },
            { "type": "text", "text": "strong", "bold": true },
            { "type": "text", "text": ". See " },
            { "type": "link", "url": "https://example.com/care", "children": [{ "type": "text", "text": "how to care for it" }] }
          ]
        },
        {
          "type": "list",
          "format": "unordered",
          "children": [{ "type": "list-item", "children": [{ "type": "text", "text": "Oil it once a year" }] }]
        }
      ],
      "cover": { "url": "/uploads/oak_1a2b3c.jpg", "alternativeText": "A plank of oak" },
      "category": { "name": "Wood" }
    }
  ],
  "meta": { "pagination": { "page": 1, "pageSize": 100, "pageCount": 1, "total": 1 } }
}
```

2. **Make a list of posts from it**
   Put the address of your Strapi in the first line. The program understands both kinds of rich text, the blocks and Markdown, and the answers of Strapi 4 and 5.

```sh
jq '
"https://cms.example.com" as $site
| def html:
    if type == "string" then .
    elif type == "array" then map(html) | join("")
    elif type != "object" then ""
    elif .type == "text" then
      reduce (["bold", "strong"], ["italic", "em"], ["underline", "u"], ["strikethrough", "s"], ["code", "code"]) as [$mark, $tag]
        (. ; if .[$mark] then .in = "<\($tag)>\(.in // (.text // "" | @html))</\($tag)>" else . end)
      | .in // (.text // "" | @html)
    elif .type == "image" then "<p><img src=\"\(.image.url | @html)\" alt=\"\(.image.alternativeText // "" | @html)\"></p>"
    else (.children | html) as $in
      | if .type == "link" then "<a href=\"\(.url | @html)\">\($in)</a>"
        elif .type == "heading" then ([.level, 2] | max) as $n | "<h\($n)>\($in)</h\($n)>"
        elif .type == "list" then (if .format == "ordered" then "ol" else "ul" end) as $tag | "<\($tag)>\($in)</\($tag)>"
        else ({ "paragraph": "p", "quote": "blockquote", "code": "pre", "list-item": "li" }[.type // ""] // "p") as $tag
          | "<\($tag)>\($in)</\($tag)>" end
    end;
  def each: if type == "object" and has("data") then .data else . end
    | if type == "array" then .[] else . end | .attributes? // . | objects;
  def one: first(each) // null;
  [.data[] | one
  | (.cover | one) as $file
  | {
      title, slug,
      body: (.body // "" | html),
      image: (if $file.url then (if $file.url | startswith("/") then $site + $file.url else $file.url end) else null end),
      image_alt: $file.alternativeText,
      categories: [.category | each | .name // empty],
      published_at: .publishedAt,
      status: (if .publishedAt then "published" else "draft" end)
    }]
' strapi.json > posts.json
```

3. **Open Settings, then Import, and choose posts.json**
   The name of the file becomes the name of the content type. Look at the plan: next to each column you can choose another kind of field.
4. **Choose Start the import, and read the report**
5. **Do the same for your other content**
   One file for each kind. Pages are best built again from [sections](@/write/sections.md): Strapi knows their texts, and not how they look.

We tried this with files that have the form its docs describe, not with a real site.

## What comes along

| Comes along | Does not |
| --- | --- |
| Texts with their formats, links, lists and pictures | Components and dynamic zones, unless you add their fields |
| The picture of each entry, with its description | Users, roles, and plugins |
| Categories, as a content type of their own | Other languages: see below |
| Dates and slugs | Your own code in Strapi |

- **More than 100 entries:** add `&pagination[page]=2` to the address and make a second file. What is here already is found again and left out.
- **Drafts.** Strapi 5 gives them with `&status=draft`, and only with a token.
- **Other languages.** Add `&locale=pt-BR` for one file for each language. They come in as separate posts, so [link the translations](@/write/translate.md) afterwards.

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old system did not answer, or shows its files only to people who sign in. Make them public for the time of the import, then choose **Try again** in the report.
- **A text is only a row of signs.** It came as data and not as text. Look at step 2 again: the name of the field may be another one at your site.
- **`jq: command not found`** The program is called jq, and every package manager has it.

Everything else is in [All about importing](@/run/import.md). Programs can write to Gesso without a file too: [Write through the API](@/build/write-api.md).
