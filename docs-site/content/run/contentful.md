+++
title = "Move from Contentful"
description = "Turn the entries of the delivery API into a list, with formats and pictures, and import it."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave Contentful online until you are done. Gesso fetches the pictures from there.

1. **Get the entries of one kind**
   The key is under **Settings**, **API keys**. It is the one for the Content Delivery API, which has only what is published. `blogPost` is the ID of the content type.

<!-- not run: it needs a site in Contentful -->
```sh
curl -sS 'https://cdn.contentful.com/spaces/<space>/environments/master/entries?content_type=blogPost&limit=1000' \
  -H 'Authorization: Bearer <key>' > contentful.json
```

   The file looks like this, with many more lines:

<!-- file: contentful.json -->
```json
{
  "total": 1,
  "items": [
    {
      "sys": { "id": "5KsDBWseXY6QegucYAoacS", "createdAt": "2024-03-06T09:00:00.000Z" },
      "fields": {
        "title": "Why we like oak",
        "slug": "why-oak",
        "body": {
          "nodeType": "document",
          "content": [
            { "nodeType": "heading-2", "content": [{ "nodeType": "text", "value": "It lasts", "marks": [] }] },
            {
              "nodeType": "paragraph",
              "content": [
                { "nodeType": "text", "value": "Oak is ", "marks": [] },
                { "nodeType": "text", "value": "strong", "marks": [{ "type": "bold" }] },
                { "nodeType": "text", "value": ". See ", "marks": [] },
                {
                  "nodeType": "hyperlink",
                  "data": { "uri": "https://example.com/care" },
                  "content": [{ "nodeType": "text", "value": "how to care for it", "marks": [] }]
                }
              ]
            },
            {
              "nodeType": "unordered-list",
              "content": [
                {
                  "nodeType": "list-item",
                  "content": [{ "nodeType": "paragraph", "content": [{ "nodeType": "text", "value": "Oil it once a year", "marks": [] }] }]
                }
              ]
            }
          ]
        },
        "heroImage": { "sys": { "type": "Link", "linkType": "Asset", "id": "4shwYI3POEGkw0Eg6kcyaQ" } }
      }
    }
  ],
  "includes": {
    "Asset": [
      {
        "sys": { "id": "4shwYI3POEGkw0Eg6kcyaQ" },
        "fields": { "title": "A plank of oak", "file": { "url": "//images.ctfassets.net/abc/oak.jpg" } }
      }
    ]
  }
}
```

2. **Make a list of posts from it**
   `title`, `slug`, `body` and `heroImage` are the IDs of the fields. Put yours there. A field that is plain or long text needs no other change.

```sh
jq '
def html:
  (.content // [] | map(html) | join("")) as $in
  | { "paragraph": "p", "blockquote": "blockquote", "unordered-list": "ul", "ordered-list": "ol",
      "list-item": "li", "table": "table", "table-row": "tr", "table-cell": "td", "table-header-cell": "th",
      "heading-1": "h2", "heading-2": "h2", "heading-3": "h3", "heading-4": "h4", "heading-5": "h5", "heading-6": "h6"
    }[.nodeType // ""] as $tag
  | if .nodeType == "text" then
      reduce .marks[]?.type as $mark (.value // "" | @html;
        ({ "bold": "strong", "italic": "em", "underline": "u", "code": "code" }[$mark // ""]) as $tag
        | if $tag then "<\($tag)>\(.)</\($tag)>" else . end)
    elif .nodeType == "hyperlink" then "<a href=\"\(.data.uri | @html)\">\($in)</a>"
    elif .nodeType == "hr" then "<hr>"
    elif $tag then "<\($tag)>\($in)</\($tag)>"
    else $in end;
.includes.Asset as $files
| [.items[] | ((.fields.heroImage | if type == "array" then .[0] else . end | .sys?.id?) // null) as $image
  | (first($files[]? | select(.sys.id == $image)) // null) as $file
  | {
      title: .fields.title,
      slug: .fields.slug,
      body: (.fields.body | if type == "object" then html else . end),
      image: (if $file.fields.file.url then "https:" + $file.fields.file.url else null end),
      image_alt: $file.fields.title,
      published_at: .sys.createdAt,
      status: "published"
    }]
' contentful.json > posts.json
```

3. **Open Settings, then Import, and choose posts.json**
   The name of the file becomes the name of the content type. Look at the plan: next to each column you can choose another kind of field.
4. **Choose Start the import, and read the report**
5. **Do the same for your other content**
   One file for each kind. Pages are best built again from [sections](@/write/sections.md): Contentful knows their texts, and not how they look.

We tried this with files that have the form its docs describe, not with a real site.

## What comes along

| Comes along | Does not |
| --- | --- |
| Texts with their formats, links and lists | Entries and pictures inside a text |
| The picture of each post, with its title as description | Drafts, as this API does not have them |
| Dates and slugs | Users, roles, workflows and history |
| Fields you add to the list in step 2 | Other languages: see below |

- **More than 1,000 entries:** add `&skip=1000` to the address and make a second file. What is here already is found again and left out.
- **Dates.** `createdAt` is the day an entry was made. If you have a field with the day of publication, take that.
- **Other languages.** Add `&locale=pt-BR` to the address for one file for each language. They come in as separate posts, so [link the translations](@/write/translate.md) afterwards.

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old system did not answer, or shows its files only to people who sign in. Make them public for the time of the import, then choose **Try again** in the report.
- **A text is only a row of signs.** It came as data and not as text. Look at step 2 again: the name of the field may be another one at your site.
- **`jq: command not found`** The program is called jq, and every package manager has it.

Everything else is in [All about importing](@/run/import.md). Programs can write to Gesso without a file too: [Write through the API](@/build/write-api.md).
