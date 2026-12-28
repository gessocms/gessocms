+++
title = "Move from Payload"
description = "Read the documents over REST, turn Lexical text into HTML, and import the list."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave Payload online until you are done. Gesso fetches the pictures from there.

1. **Get the documents of one collection**
   `posts` is the slug of the collection. What visitors may read needs no key.

<!-- not run: it needs a site in Payload -->
```sh
curl -sS 'https://cms.example.com/api/posts?depth=1&limit=1000' > payload.json
```

   The file looks like this, with many more lines:

<!-- file: payload.json -->
```json
{
  "docs": [
    {
      "id": "65f0c1a2b3c4d5e6f7a8b9c0",
      "title": "Why we like oak",
      "slug": "why-oak",
      "_status": "published",
      "publishedAt": "2024-03-06T09:00:00.000Z",
      "heroImage": { "url": "/api/media/file/oak.jpg", "alt": "A plank of oak" },
      "categories": [{ "title": "Wood" }],
      "content": {
        "root": {
          "type": "root",
          "children": [
            { "type": "heading", "tag": "h2", "children": [{ "type": "text", "text": "It lasts", "format": 0 }] },
            {
              "type": "paragraph",
              "children": [
                { "type": "text", "text": "Oak is ", "format": 0 },
                { "type": "text", "text": "strong", "format": 1 },
                { "type": "text", "text": ". See ", "format": 0 },
                {
                  "type": "link",
                  "fields": { "url": "https://example.com/care" },
                  "children": [{ "type": "text", "text": "how to care for it", "format": 0 }]
                }
              ]
            },
            {
              "type": "list",
              "tag": "ul",
              "children": [{ "type": "listitem", "children": [{ "type": "text", "text": "Oil it once a year", "format": 0 }] }]
            }
          ]
        }
      }
    }
  ],
  "totalDocs": 1
}
```

2. **Make a list of posts from it**
   Put the address of your Payload in the first line, and the names of your fields where `heroImage`, `categories` and `content` stand. This reads the rich text of the Lexical editor, which is the usual one.

```sh
jq '
"https://cms.example.com" as $site
| def whole: if startswith("/") then $site + . else . end;
  def one: (if type == "array" then .[0] else . end | objects) // null;
  def html:
    (.children // [] | map(html) | join("")) as $in
    | if .type == "text" then
        . as $text
        | reduce ([1, "strong"], [2, "em"], [4, "s"], [8, "u"], [16, "code"], [32, "sub"], [64, "sup"]) as [$bit, $tag]
            (.text // "" | @html; if (($text.format // 0) / $bit | floor) % 2 == 1 then "<\($tag)>\(.)</\($tag)>" else . end)
      elif .type == "linebreak" then "<br>"
      elif .type == "horizontalrule" then "<hr>"
      elif .type == "link" or .type == "autolink" then
        if .fields.url then "<a href=\"\(.fields.url | @html)\">\($in)</a>" else $in end
      elif .type == "upload" and (.value.url? != null) then "<p><img src=\"\(.value.url | whole | @html)\" alt=\"\(.value.alt // "" | @html)\"></p>"
      elif .type == "heading" then (if .tag == "h1" then "h2" else .tag end) as $tag | "<\($tag)>\($in)</\($tag)>"
      elif .type == "list" then "<\(.tag)>\($in)</\(.tag)>"
      else ({ "paragraph": "p", "quote": "blockquote", "listitem": "li" }[.type // ""]) as $tag
        | if $tag then "<\($tag)>\($in)</\($tag)>" else $in end
      end;
  [.docs[] | (.heroImage | one) as $file | {
      title, slug,
      body: (.content | if type == "object" then .root | html else . end),
      image: (if $file.url then $file.url | whole else null end),
      image_alt: $file.alt,
      categories: [.categories[]? | .title?],
      published_at: (.publishedAt // .createdAt),
      status: (._status // "published")
    }]
' payload.json > posts.json
```

3. **Open Settings, then Import, and choose posts.json**
   The name of the file becomes the name of the content type. Look at the plan: next to each column you can choose another kind of field.
4. **Choose Start the import, and read the report**
5. **Do the same for your other content**
   One file for each kind. Pages are best built again from [sections](@/write/sections.md): Payload knows their texts, and not how they look.

We tried this with files that have the form its docs describe, not with a real site.

## What comes along

| Comes along | Does not |
| --- | --- |
| Texts with their formats, links, lists and pictures | Blocks of your own inside a text |
| The picture of each document, with its description | Users, access rules, hooks and other code |
| Categories, as a content type of their own | Versions |
| Dates and slugs | Links from a text to another document: their words stay |

- **More than 1,000 documents:** add `&page=2` to the address and make a second file. What is here already is found again and left out.
- **Drafts** need `&draft=true` and somebody who is signed in, so send the header `Authorization` that your Payload asks for.

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old system did not answer, or shows its files only to people who sign in. Make them public for the time of the import, then choose **Try again** in the report.
- **A text is only a row of signs.** It came as data and not as text. Look at step 2 again: the name of the field may be another one at your site.
- **`jq: command not found`** The program is called jq, and every package manager has it.

Everything else is in [All about importing](@/run/import.md). Programs can write to Gesso without a file too: [Write through the API](@/build/write-api.md).
