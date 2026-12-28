+++
title = "Move from Drupal"
description = "Read articles with their pictures, tags and addresses over the JSON:API of Drupal, and import the list."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave the old site online until you are done. Gesso fetches the pictures from there, and changes nothing on it.

Drupal has no export of its content. It can give it as JSON, with a module that comes with Drupal 8.7 and later.

1. **Turn on the module JSON:API**
   In Drupal under **Extend**. It gives visitors nothing that they could not read before.
2. **Get the articles**
   `article` is the machine name of the content type.

<!-- not run: it needs a site with Drupal -->
```sh
curl -sS -g 'https://www.example.com/jsonapi/node/article?include=field_image,field_tags,uid' > drupal.json
```

   The file looks like this, with many more lines:

<!-- file: drupal.json -->
```json
{
  "data": [
    {
      "type": "node--article",
      "id": "6f1d3a52-7a2f-4a0f-8a37-2f6b1f0c9d11",
      "attributes": {
        "status": true,
        "title": "Why we like oak",
        "created": "2024-03-06T09:00:00+00:00",
        "path": { "alias": "/journal/why-oak", "langcode": "en" },
        "body": {
          "value": "<h2>It lasts</h2><p>Oak is <strong>strong</strong>. See <a href=\"https://example.com/care\">how to care for it</a>.</p><ul><li>Oil it once a year</li></ul>",
          "format": "basic_html",
          "processed": "<h2>It lasts</h2><p>Oak is <strong>strong</strong>. See <a href=\"https://example.com/care\">how to care for it</a>.</p><ul><li>Oil it once a year</li></ul>",
          "summary": "Oak lasts."
        }
      },
      "relationships": {
        "field_image": { "data": { "type": "file--file", "id": "f1", "meta": { "alt": "A plank of oak" } } },
        "field_tags": { "data": [{ "type": "taxonomy_term--tags", "id": "t1" }] },
        "uid": { "data": { "type": "user--user", "id": "u1" } }
      }
    }
  ],
  "included": [
    { "type": "file--file", "id": "f1", "attributes": { "uri": { "url": "/sites/default/files/oak.jpg" } } },
    { "type": "taxonomy_term--tags", "id": "t1", "attributes": { "name": "Wood" } },
    { "type": "user--user", "id": "u1", "attributes": { "display_name": "Mara Lind" } }
  ]
}
```

3. **Make a list of posts from it**
   Put the address of your site in the first line.

```sh
jq '
"https://www.example.com" as $site
| (.included // [] | INDEX(.id)) as $more
| [.data[] | .relationships as $to | .attributes
  | ($to.field_image.data | if type == "array" then .[0] else . end) as $image
  | {
      title,
      body: (.body.processed // .body.value),
      excerpt: .body.summary,
      image: (if $image then $more[$image.id].attributes.uri.url else null end
        | if . then (if startswith("/") then $site + . else . end) else null end),
      image_alt: $image.meta.alt,
      tags: [$to.field_tags.data[]? | $more[.id].attributes.name],
      author: (if $to.uid.data then $more[$to.uid.data.id].attributes.display_name else null end),
      published_at: .created,
      permalink: .path.alias,
      status: (if .status then "published" else "draft" end)
    }]
' drupal.json > posts.json
```

4. **Open Settings, then Import, and choose posts.json**
   The name of the file becomes the name of the content type.
5. **Look at the plan, then choose Start the import**
   Old addresses such as `/journal/why-oak` lead to the new posts, because the list has them as `permalink`.
6. **Do the same for your other content types**

We tried this with files that have the form its docs describe, not with a real site.

## What comes along

| Comes along | Does not |
| --- | --- |
| Articles with their formats, dates and old addresses | Pages of Layout Builder and Paragraphs, unless you add their fields |
| The picture of each article, with its description | Comments, and the accounts of visitors |
| Tags and authors, as content types of their own | Views, blocks, menus and the theme |
| Your own fields, if you add them to the list | Drafts, as visitors cannot read them |

- **More than 50 articles:** Drupal gives 50 at a time. Add `&page[offset]=50` to the address and make a second file, and so on. What is here already is found again and left out.
- **Pages.** Save the few that matter with your browser, pack them into a `.zip` and [import them as web pages](@/run/import.md#get-the-file). Or build them again from [sections](@/write/sections.md).
- **Only the newest posts?** If your site has a feed at `/rss.xml`, enter its address under **From an address**, and leave the steps above out.
## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old system did not answer, or shows its files only to people who sign in. Make them public for the time of the import, then choose **Try again** in the report.
- **An empty column.** The field has another name at your site. Look into the file of step 1 for it.
- **`jq: command not found`** The program is called jq, and every package manager has it.

Everything else is in [All about importing](@/run/import.md). Programs can write to Gesso without a file too: [Write through the API](@/build/write-api.md).
