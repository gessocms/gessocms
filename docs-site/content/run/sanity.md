+++
title = "Move from Sanity"
description = "Ask for the documents, turn Portable Text into HTML, and import the list."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave Sanity online until you are done. Gesso fetches the pictures from there.

1. **Ask for the documents of one kind**
   `<project>` is the ID of the project, and `production` the dataset. The question names the fields, and fetches the address of the picture and the names that a document refers to.

<!-- not run: it needs a site in Sanity -->
```sh
curl -sS -G 'https://<project>.api.sanity.io/v2024-01-01/data/query/production' --data-urlencode 'query=
*[_type == "post"]{ title, "slug": slug.current, publishedAt, "image": mainImage.asset->url,
  "image_alt": mainImage.alt, "author": author->name, "categories": categories[]->title, body }' > sanity.json
```

   The file looks like this, with many more lines:

<!-- file: sanity.json -->
```json
{
  "result": [
    {
      "title": "Why we like oak",
      "slug": "why-oak",
      "publishedAt": "2024-03-06T09:00:00Z",
      "image": "https://cdn.sanity.io/images/abc/production/oak-800x600.jpg",
      "image_alt": "A plank of oak",
      "author": "Mara Lind",
      "categories": ["Wood"],
      "body": [
        { "_type": "block", "style": "h2", "markDefs": [], "children": [{ "_type": "span", "text": "It lasts", "marks": [] }] },
        {
          "_type": "block",
          "style": "normal",
          "markDefs": [{ "_key": "a1", "_type": "link", "href": "https://example.com/care" }],
          "children": [
            { "_type": "span", "text": "Oak is ", "marks": [] },
            { "_type": "span", "text": "strong", "marks": ["strong"] },
            { "_type": "span", "text": ". See ", "marks": [] },
            { "_type": "span", "text": "how to care for it", "marks": ["a1"] }
          ]
        },
        {
          "_type": "block",
          "style": "normal",
          "listItem": "bullet",
          "level": 1,
          "markDefs": [],
          "children": [{ "_type": "span", "text": "Oil it once a year", "marks": [] }]
        }
      ]
    }
  ]
}
```

2. **Make a list of posts from it**
   This turns the text, which Sanity calls Portable Text, into HTML. The rest stays as you asked for it.

```sh
jq '
def html:
  reduce .[] as $block (""; . as $before
    | if $block._type != "block" then . else
        ([$block.children[]? | reduce .marks[]? as $mark (.text // "" | @html;
            (first($block.markDefs[]? | select(._key == $mark)) // null) as $link
            | ({ "strong": "strong", "em": "em", "underline": "u", "strike-through": "s", "code": "code" }[$mark]) as $tag
            | if $link.href then "<a href=\"\($link.href | @html)\">\(.)</a>"
              elif $tag then "<\($tag)>\(.)</\($tag)>" else . end)] | join("")) as $in
        | (if $block.listItem == "number" then "ol" elif $block.listItem then "ul" else null end) as $list
        | ({ "h1": "h2", "h2": "h2", "h3": "h3", "h4": "h4", "h5": "h5", "h6": "h6", "blockquote": "blockquote" }[$block.style // ""] // "p") as $tag
        | if $list == null then "\($before)<\($tag)>\($in)</\($tag)>"
          elif $before | endswith("</\($list)>") then "\($before | rtrimstr("</\($list)>"))<li>\($in)</li></\($list)>"
          else "\($before)<\($list)><li>\($in)</li></\($list)>" end
      end);
[.result[] | .body |= (if type == "array" then html else . end) | .status = "published"]
' sanity.json > posts.json
```

3. **Open Settings, then Import, and choose posts.json**
   The name of the file becomes the name of the content type. Look at the plan: next to each column you can choose another kind of field.
4. **Choose Start the import, and read the report**
5. **Do the same for your other content**
   One file for each kind. Pages are best built again from [sections](@/write/sections.md): Sanity knows their texts, and not how they look.

We tried this with files that have the form its docs describe, not with a real site.

## What comes along

| Comes along | Does not |
| --- | --- |
| Texts with their formats, links and lists | Pictures and blocks of your own inside a text |
| The picture of each post | Lists inside lists: they become one level |
| Authors and categories, as content types of their own | Drafts, as the question has only what is published |
| Dates and slugs | The history, and the forms of your studio |

- **Your fields have other names?** Change them in the question, and keep the names on the left, such as `"image"`: Gesso knows them.
- **A private dataset** needs `-H 'Authorization: Bearer <token>'`.

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old system did not answer, or shows its files only to people who sign in. Make them public for the time of the import, then choose **Try again** in the report.
- **A text is only a row of signs.** It came as data and not as text. Look at step 2 again: the name of the field may be another one at your site.
- **`jq: command not found`** The program is called jq, and every package manager has it.

Everything else is in [All about importing](@/run/import.md). Programs can write to Gesso without a file too: [Write through the API](@/build/write-api.md).
