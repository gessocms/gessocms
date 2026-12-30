# Build a website with Gesso

This page is for an AI agent that works on somebody's computer. You help them build a website with Gesso, a CMS that is one program and one folder. You are done when the person can open the website on this computer, change it in the editor, and has decided themselves what is online.

## 1. Look first

Read the folder that you are in, and use what the person has told you already. If you do not know what the website is for, ask one question: **What is the website for, and who should be able to change it?**

- **Nothing is there yet:** go on with step 2.
- **A folder `data` with `gesso.db` in it, or a Gesso that answers at `http://localhost:4848`:** that is a website already. Do not set up another one. Go on with step 4.
- **A website made with something else:** ask before you replace anything. [Moving to Gesso](https://docs.gessocms.com/run/import/) says what comes along.
- **They want to keep their own frontend, such as Astro:** Gesso is then the place where people write. Follow [A site with Astro](https://docs.gessocms.com/build/astro/) instead of this page.

## 2. Start Gesso

On Linux and macOS:

```sh
curl -fsSL https://gessocms.com/install.sh | sh
~/.local/bin/gesso
```

- Start it in the folder of the project, and leave it running in the background.
- If the installer says that there is no release, [build it from the source](https://docs.gessocms.com/run/install/#build-it-from-the-source). That takes minutes and a lot of memory, so say so before you begin.
- [Windows and Docker](https://docs.gessocms.com/run/install/#windows) have a way of their own.
- If port 4848 is taken, add `--addr 127.0.0.1:4849` and use that port everywhere below.
- Gesso keeps everything in the folder `data`, secrets too. If the project uses git, add `/data/` and `/.gesso-key` to `.gitignore` now.

## 3. The person makes the account

Ask them to do this. Never ask for their password or their recovery key, and do not make the account for them.

1. Open `http://localhost:4848`, with `localhost` and not `127.0.0.1`.
2. Enter a name, a mail address and a password of at least 15 characters, and save the recovery key.
3. Name the site and choose a starting point. Suggest one that fits, for example Local business, Restaurant, Portfolio or Blog.

## 4. The person gives you a key

Ask them to open **Settings**, then **AI** and **AI apps**, and to make a key with the level **Suggest changes**. They save it in the file `.gesso-key` in the folder of the project, not in the chat. Do not print it.

With this key you can read the site and suggest changes. You cannot publish, and nothing that visitors see changes before the person keeps it.

## 5. Build

Gesso speaks MCP at `/mcp`. You can call it from the shell right away:

```sh
curl -sS -H "Authorization: Bearer $(cat .gesso-key)" -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' http://localhost:4848/mcp
```

The answer describes every tool with its fields. Go by it and do not guess names. Call a tool like this:

```sh
curl -sS -H "Authorization: Bearer $(cat .gesso-key)" -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_site","arguments":{}}}' \
  http://localhost:4848/mcp
```

1. **Read.** `get_site` shows the pages and the menu, with `{"part":"blocks"}` what a page can be made of, and with `{"part":"design"}` the colors and sizes. `read_content` with `{"at":"/"}` shows the start page, each block with its ref.
2. **Suggest.** `edit_content` changes what is there, `create_content` makes a page, and `edit_site` changes the menu and the design. The first answer names a change, such as `ch_7k2m`. Send it along as `change`, so that everything is in one review.
3. **Check.** `read_change` shows everything before and after, and what is still wrong.

Write for this website, not for any website. The starting point has made-up prices, addresses and hours. Replace them with what the person told you, and ask for what you do not know. Never make up facts, reviews or customers.

One minute has room for 60 calls, and one call for up to 100 edits. If an answer begins with an error, nothing was changed, and it says why.

## 6. The person decides

Give them the link to the review that is in each answer. There they see every change before and after, and **Keep** or **Discard** it. The menu, the design and redirects are live as soon as they are kept. Pages go live when the person publishes them.

`read_change` tells you what they kept and what they wrote back. Then look at `http://localhost:4848/` yourself.

At the end, say in a few lines: the address of the website and of the editor, `http://localhost:4848/editor/`, what is done, and what is missing or does not work yet.

## Later, and only if they ask

- **Put it on the internet:** [the ways to do it](https://docs.gessocms.com/run/internet/). Do not buy, sign up for or deploy anything without a yes.
- **Content types and fields**, for example for events or products: people make them in the editor, or you do [from the command line](https://docs.gessocms.com/build/command-line/). That needs another key, with more rights.
- **Stay connected:** [tools for AI apps](https://docs.gessocms.com/build/ai-tools/) has the address, the limits and how to connect an app for good.
- When you are finished, the person can delete the key under **AI apps**. It stops working at once.
