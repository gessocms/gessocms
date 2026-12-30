# Build a website with Gesso

You are an AI agent on somebody's computer, and they want a website. Gesso is the CMS for it: one program, one folder, and tools that you call over MCP. You write the website as suggestions. The person sees each one before and after, keeps what they like, and publishes it.

| You | The person |
| --- | --- |
| Start Gesso | Makes the account |
| Write pages, texts, the menu and the colors, as suggestions | Gives you a key |
| Check your work and fix what is still open | Keeps or discards each suggestion |
| Say what is done and what is missing | Publishes, and decides about the internet |

**You are done when** the website runs on this computer, says what is true about this person or business, and they have the link to look at it.

**Rules for the whole way**

- Never ask for their password or their recovery key, and do not make the account for them.
- Never print the key, and never commit it.
- Never make up facts, prices, reviews or customers. What you do not know, you ask for or leave out.
- Do not deploy, buy or sign up for anything without a yes.

## 1. See what is there

Read this folder and what the person has told you. You need to know what the website is for, who it is for, and what a visitor should do there. Ask for what is missing in one message, not one question at a time.

| You find | You do |
| --- | --- |
| Nothing yet | Go on with step 2 |
| `data/gesso.db`, or a Gesso that answers at `http://localhost:4848` | That is a website already. Do not set up another one. Start it if it does not run, and go on with step 4 |
| A website made with something else | Ask before you replace anything. [Moving to Gesso](https://docs.gessocms.com/run/import/) says what comes along |
| A frontend they want to keep, such as Astro | Gesso is then the place where people write. Follow [A site with Astro](https://docs.gessocms.com/build/astro/) instead of this page |

## 2. Start Gesso

On Linux and macOS, in the folder of the project:

```sh
curl -fsSL https://gessocms.com/install.sh | sh
~/.local/bin/gesso
```

It keeps running, so start it in the background. It is ready when this answers `ok`:

```sh
curl -fsS http://localhost:4848/healthz
```

- If the installer says that there is no release, [build it from the source](https://docs.gessocms.com/run/install/#build-it-from-the-source). That takes minutes and a lot of memory, so say so before you begin.
- [Windows and Docker](https://docs.gessocms.com/run/install/#windows) have a way of their own.
- If port 4848 is taken, add `--addr 127.0.0.1:4849` and use that port everywhere below.
- Gesso keeps everything in the folder `data`, secrets too. If the project uses git, add `/data/` and `/.gesso-key` to `.gitignore` now.

## 3. The person makes the account and a key

Send them these steps in one message, and wait:

1. Open `http://localhost:4848`, with `localhost` and not `127.0.0.1`.
2. Enter a name, a mail address and a password of at least 15 characters, and save the recovery key.
3. Name the site and choose a starting point. Suggest the one that fits, for example Local business, Restaurant, Portfolio or Blog.
4. Open **Settings**, then **AI** and **AI apps**, and make a key with the level **Suggest changes**.
5. Save the key in the file `.gesso-key` in the folder of the project, not in the chat.

Tell them too: `data/secret.key` belongs in a safe place outside this folder, because backups leave it out.

Then run `chmod 600 .gesso-key`. With this key you can read the site and suggest changes. You cannot publish.

## 4. Connect

Gesso speaks MCP at `/mcp`. You need no setup for it, the shell is enough. Save this as `gesso-call.sh` beside the key. Long arguments go into a file, so that no quote in a text breaks the call.

```sh
#!/bin/sh
# sh gesso-call.sh                      the list of tools
# sh gesso-call.sh TOOL ARGUMENTS.json  one call, with its arguments from a file
# sh gesso-call.sh TOOL '{"at":"/"}'    the same, with short arguments
if [ -f "$2" ]; then args=$(cat "$2"); else args=$2; fi
[ -n "$args" ] || args='{}'
if [ $# = 0 ]; then body='{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
else body='{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"'$1'","arguments":'$args'}}'; fi
printf %s "$body" | curl -sS -H "Authorization: Bearer $(cat .gesso-key)" \
  -H 'Content-Type: application/json' -d @- http://localhost:4848/mcp |
  awk '{ gsub(/\\n/, "\n"); gsub(/\\"/, "\""); print }'
```

Call it once without anything. The answer describes every tool with its fields: go by it, and do not guess names. If you would rather have the tools in your own list, [connect Gesso as an MCP server](https://docs.gessocms.com/build/ai-tools/).

## 5. Read before you write

| Call | You get |
| --- | --- |
| `get_site` `{}` | The name, the menu, the pages, the content types, and what your key may do |
| `get_site` `{"part":"blocks"}` | All blocks, and ready-made sections such as `opening`, `prices`, `questions` and `contact`, with the texts that each takes |
| `get_site` `{"part":"design"}` | The names of the colors, sizes and fonts, with their values |
| `read_content` `{"at":"/"}` | The start page, one line for each block with its ref, such as `[dvxk]` |

The starting point is a finished website of a business that does not exist. Its name, prices, address, hours and people are made up. Go through every page and list what has to go. Look at the design too: the line in the footer (`footer.text`) is on every page and in none of them.

## 6. Write

Prefer the ready-made sections to blocks of your own: they have the look of the site, and work on a phone.

A new page, with `create_content`:

```json
{
  "kind": "page",
  "title": "Our bread",
  "description": "Sourdough, rolls and cake from our own oven.",
  "blocks": [
    { "kind": "heading", "level": 1, "text": "Our bread" },
    { "kind": "text", "text": "Baked every morning." },
    { "section": "action", "texts": { "title": "Order for Saturday", "text": "Call us by Friday noon.", "button": "Contact us", "link": "/contact" } }
  ]
}
```

- Give every text that a section takes. One that you leave out keeps its example words. If you do not want it, give `""`.
- Each page has one heading of level 1. Most sections begin with level 2, so set `level` of the first heading to 1 if the page has no other.
- A map is an `embed` with `href` `https://maps.google.com/maps?q=8 Mill Lane, Porto&output=embed`, with the spaces as `%20`.

The answer names a change, such as `ch_7k2m`. Send it along as `change` in every call from now on, so that the person has one review and not twenty.

What is there already, with `edit_content`. `at` is the address of the page, `#`, and the ref that you read, or `title` or `description` for those of the page:

```json
{
  "change": "ch_7k2m",
  "note": "The start page is about bread now",
  "edits": [
    { "at": "/#description", "do": "set", "value": "Sourdough, rye and cake, baked every morning." },
    { "at": "/#dvxk", "do": "set", "value": "Bread from the oven next door" },
    { "at": "/#8dhg", "do": "replace_text", "find": "12 Garden Street", "with": "8 Mill Lane" },
    { "at": "/#gy5g", "do": "remove" },
    { "at": "/#ph9p", "do": "insert", "place": "after", "blocks": [{ "section": "questions", "texts": { "title": "Good to know", "questions": [{ "question": "Do you bake on Sundays?", "answer": "No, we are closed." }] } }] }
  ]
}
```

The menu, the colors, the footer and the button of the header, with `edit_site`. `menu` is the whole new menu:

```json
{
  "change": "ch_7k2m",
  "note": "Our bread in the menu, and a warm color",
  "menu": [{ "label": "Our bread", "to": "/our-bread" }, { "label": "Contact", "to": "/contact" }],
  "design": {
    "color.accent": "#8a3b12",
    "footer.text": "8 Mill Lane. Tuesday to Sunday, 7:30 to 14:00.",
    "header.button.label": "Order by phone",
    "header.button.to": "/contact"
  }
}
```

A picture of theirs, with `add_media` and `name` and `alt`. The answer has an address that takes the file once, with `curl -T`, and the address `media/…` to show it with.

The `note` of your last call is the title of the whole review, so let it say what the review is about, also when that call was a small one.

**Write for this person.** Short sentences, their own words, one next step on each page. A picture says in `alt` what it shows. Each page has a `description` for search engines.

## 7. Check your own work

1. `read_change` with the change shows everything before and after. Fix each line that begins with **to fix**, such as example words that are still there.
2. No name, price, address or person of the starting point may be left. For the pages that were there, compare what `read_change` lists with what you read in step 5: `read_content` shows them as they were until the person keeps the change. New pages you can read.
3. Compare every fact with what the person told you.

You cannot see how it looks before it is online. The person can, in the review, so ask them to look at each page there.

## 8. Hand it over

Give them the review link that is in each answer, and say what they do there: **Keep** or **Discard**, then publish the pages. The menu and the colors are live as soon as they are kept. Pages are live when they are published.

Then say, in a few lines:

- the website, `http://localhost:4848/`, which leads to the editor until the start page is published, and the editor, `http://localhost:4848/editor/`
- what is done, and what you left out because you did not know it
- what is not working yet, if anything

Ask what they want different. When they say that it is done, check it: `read_change` says what they kept, what they discarded and what they wrote back, and each page has to answer at its address. If something could not be kept, ask for the exact words on the screen, and for which part.

When everything is online, open each page, look at it on a wide and on a narrow window if you can, and suggest what you would still repair. Then delete `gesso-call.sh` and the files with arguments.

## If something goes wrong

A call is done completely or not at all. An answer with `"isError": true` begins with a code, says why, and has changed nothing.

| You see | It means |
| --- | --- |
| No connection | Gesso does not run, or on another port |
| 401 | The key is wrong, over or deleted. Ask for a new one |
| `ref_not_found`, `changed_since`, `text_not_found` | Somebody changed the page. Read it again and use what is there now |
| `unknown_field`, `unknown_kind`, `value_refused` | The answer lists what is allowed. Correct it and send it again |
| `needs_design`, `needs_person` | Your key may not do this. Tell the person, who can do it in the editor |
| `slow_down` or 429 | 60 calls in a minute are the limit, with up to 100 edits in one call. Wait a minute, and put edits together |

## Later, and only if they ask

- **Put it on the internet:** [the ways to do it](https://docs.gessocms.com/run/internet/).
- **Content types and fields**, for example for events or products: people make them in the editor, or you do [from the command line](https://docs.gessocms.com/build/command-line/). That needs another key, with more rights.
- **All pages about Gesso, for programs:** [llms.txt](https://gessocms.com/llms.txt)
- When you are finished, the person can delete the key under **AI apps**. It stops working at once.
