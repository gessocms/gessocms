+++
title = "Move from Directus"
description = "Read the items over REST, put the address of the pictures into them, and import the list."
weight = 37
[extra]
group = "Move to Gesso"
+++

Leave Directus online until you are done. Gesso fetches the pictures from there.

1. **Get the items of one collection**
   `posts` is the name of the collection. It has to be readable for everybody under **Settings**, **Access Policies**, or you send a token.

<!-- not run: it needs a site in Directus -->
```sh
curl -sS -g 'https://cms.example.com/items/posts?limit=-1&fields=*,author.first_name,author.last_name' > directus.json
```

   The file looks like this, with many more lines:

<!-- file: directus.json -->
```json
{
  "data": [
    {
      "id": 1,
      "status": "published",
      "date_created": "2024-03-06T09:00:00.000Z",
      "title": "Why we like oak",
      "slug": "why-oak",
      "image": "0c5a4d2e-6c0b-4f0e-9d9a-3b1f0f7f2c11",
      "author": { "first_name": "Mara", "last_name": "Lind" },
      "content": "<h2>It lasts</h2><p>Oak is <strong>strong</strong>. See <a href=\"https://example.com/care\">how to care for it</a>.</p><ul><li>Oil it once a year</li></ul>"
    }
  ]
}
```

2. **Make a list of posts from it**
   Put the address of your Directus in the first line. Directus gives a picture as an ID, and this makes an address of it. Texts of its editor are HTML or Markdown already, and Gesso reads both.

```sh
jq '
"https://cms.example.com" as $site
| [.data[] | {
      title, slug,
      body: .content,
      image: (if .image then "\($site)/assets/\(.image)" else null end),
      author: (if .author.last_name? then "\(.author.first_name) \(.author.last_name)" else null end),
      published_at: .date_created,
      status
    }]
' directus.json > posts.json
```

3. **Open Settings, then Import, and choose posts.json**
   The name of the file becomes the name of the content type. Look at the plan: next to each column you can choose another kind of field.
4. **Choose Start the import, and read the report**
5. **Do the same for your other content**
   One file for each kind. Pages are best built again from [sections](@/write/sections.md): Directus knows their texts, and not how they look.

We tried this with files that have the form its docs describe, not with a real site.

## What comes along

| Comes along | Does not |
| --- | --- |
| Texts with their formats, links, lists and pictures | Texts of the block editor: they are data and need a program of their own |
| The picture of each item | The description of a picture, unless you add it to the list |
| Authors, as a content type of their own | Users, roles, policies, flows and dashboards |
| Dates, slugs, and which of them were drafts | Translations, which Directus keeps in a collection of their own |

- **Files.** Pictures need the right to read `directus_files` for **Public**, for as long as the import takes.
- **From the screen of Directus.** **Import / Export** in a collection writes a `.csv` or `.json` too. Gesso reads both, but pictures stay IDs there.
- **Status.** Gesso knows `published`, `draft` and `archived`. If yours are called something else, change them in step 2.

## If it went wrong

- **It is not right at all.** Choose **Take this import back** in the report. Everything it made goes away.
- **Pictures are missing.** The old system did not answer, or shows its files only to people who sign in. Make them public for the time of the import, then choose **Try again** in the report.
- **A text is only a row of signs.** It came as data and not as text. Look at step 2 again: the name of the field may be another one at your site.
- **`jq: command not found`** The program is called jq, and every package manager has it.

Everything else is in [All about importing](@/run/import.md). Programs can write to Gesso without a file too: [Write through the API](@/build/write-api.md).
