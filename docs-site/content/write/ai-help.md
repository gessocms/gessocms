+++
title = "Let AI help you write"
description = "With your own key, an AI drafts pages and posts, changes texts and describes pictures. You decide what stays."
weight = 25
[extra]
picture = "The AI settings, with the provider, the model and the place for a key"
caption = "This key is only for you. One for the whole team is below it."
group = "With others"
+++

1. **Enter a key**
   Owners open **Settings**, then **AI** and **AI settings**. Everybody else finds **AI settings** under their own name. Choose the provider and paste the key you got there. The provider charges you for each question.

<!-- picture -->

2. **Ask for something**
   Open **AI** beside a page and say what should change.

3. **Choose Keep or Discard**
   What you keep is in the draft. Read it before you publish: the AI can be wrong about facts.

Without a key, the editor does not mention AI and loads nothing for it. To use the subscription you already have for Claude or ChatGPT, [connect the app](@/write/claude.md) instead.

## Where it helps

| Where | What |
| --- | --- |
| **AI** tab beside a page | Changes the page, or the block that is selected. |
| **Home** | Drafts a page out of your ready-made sections and the colors of your theme, or a post for one of your content types. |
| Any text you write in | Writes something new, shortens, corrects mistakes, changes the tone, or translates. With words selected, it changes only those. |
| A page beside its [translation](@/write/translate.md#what-the-list-says) | Suggests every text that is not translated or not current. |
| A picture | Writes what the picture shows, for people who cannot see it. |
| A page or an item that needs [approval](@/run/roles.md) | Sums up for the reviewer what the draft changes. |

You see the words while the AI writes them, and **Cancel** stops it. Below the answer stands how many tokens it took, and how many you have used this month.

Nothing goes online by itself. A change of a page is stored as a suggestion, until you click **Keep** or **Discard**. The panel lists every change with what is there now, also one that the answer of the AI does not mention. The canvas shows old words crossed out and new ones marked, with a dashed line around each block that changes. While it does, nothing on the page can be edited. If you publish before that, Gesso asks what to do with it. A text is put in when you choose **Use it**, and undo takes it out again. A page or a post is made as a draft. **Discard** removes it.

Read what the AI wrote before you publish it. Where it does not know a fact, it is told to leave a place in square brackets, such as [price].

## One key for the team

An owner can share one key, so that not everybody needs their own: **Settings → AI → AI settings → A key for the team**. It is off until you share it. You choose who may use it, by role, and how many questions a month one person and all together can ask. The month is the calendar month in UTC.

- Somebody with a key of their own keeps using that one. It has no limit here, and does not count toward those of the team.
- Nobody can read the key again, and only owners see the last four characters. To use another one, enter it.
- Everybody sees how often they have asked. Owners see it for each person, with the tokens. Only questions and tokens are counted, not what was asked.
- At a limit, Gesso says which one it is, before anything is sent to the provider.
- The audit log says when the key was saved or removed and who may use it, never the key.

## What is sent

For a page, the server sends an outline to the provider you chose: its texts, links and blocks, the look of what you have selected, the names of your content types and pages, and the descriptions of some pictures in your library. For a text, it sends that text and the title of its page. For a picture, it sends a small version of the picture. Nothing is sent until you ask.

The key is [encrypted at rest](@/run/security.md#secrets-at-rest) and the editor only sees that a key is configured: the provider name, the model id, and a short hint. Official providers are called only on their official host, over HTTPS, after the address is checked against the egress allowlist.

## What it cannot do

The AI has no tools. It answers with words or with edits, and the server checks each edit like one of a person: it can touch what you asked about and nothing else, and only as far as your role allows. Without the permission for the design it can write, copy a block or add a ready-made section, but not change styles. Words on a page that look like an instruction can at most change what a suggestion says. A link to another website that neither you nor the text named is refused.

If a part of an answer does not fit, the AI is asked once more and told what was wrong. If that does not help, nothing is stored, and the editor says so. If somebody changed the same words while the model was writing, that is said as well.

A suggestion of the AI is a change with `source = ai` and `status = proposed` until you keep or undo it. One that nobody decides about is discarded after 30 days. You can ask 20 questions a minute.

## If it went wrong

- **The key does not work.** **Test connection** in **AI settings** says what the provider answers.
- **Nothing happened after a question.** If a part of the answer does not fit, the AI is asked once more. If that does not help, nothing is stored, and the editor says so.
- **Too many suggestions wait.** Keep or discard them before you ask again.

## Providers and models

Supported providers:

| Provider | Host | Default model |
| --- | --- | --- |
| `openai` | `api.openai.com` | `gpt-6.1-terra` |
| `anthropic` | `api.anthropic.com` | `claude-haiku-5-5` |
| `google` | `generativelanguage.googleapis.com` | `gemini-4-neon` |
| `mistral` | `api.mistral.ai` | `mistral-small-latest` |
| `groq` | `api.groq.com` | `llama-3.3-70b-versatile` |
| `xai` | `api.x.ai` | `grok-4.7` |
| `custom` | your OpenAI-compatible URL | `llama3.2` |

You can pick a preset or type any model id. **Test connection** in AI settings sends a short ping so a bad key, host, or model fails immediately.

`custom` is HTTPS to a public address by default (OpenRouter, hosted vLLM). Loopback and LAN (Ollama on `127.0.0.1`, vLLM on the LAN) stay blocked unless the process is started with `--allow-local-ai` or `GESSO_ALLOW_LOCAL_AI=true`. Link-local and cloud metadata addresses stay blocked even then. The API key is optional for a local server that does not need one. `GESSO_AI_TEST_BASE_URL` is a loopback mock origin for tests only; HTTP requests cannot set it.

The provider also gets the names and styles of your site, so a suggestion can use **Accent** or a block style in place of a color of its own. The reply is checked with the same rules as an edit by hand, and holds no more than you may do yourself.

An answer may take as long as words keep coming. If the provider is silent for two minutes, the question ends and nothing is changed. If too many suggestions wait on a page, keep or undo them before you ask again.
