+++
title = "AI"
description = "The AI tab proposes a change. You keep it or undo it."
+++

To let Claude or ChatGPT read about your site from their own app, see [AI apps](@/ai-apps.md).

The AI tab is a prompt box on the right of the editor. You describe a change. The server sends an outline of the page to the provider you configure: its texts, links and blocks, the look of what you have selected, and the names of your collections. It checks the reply and stores it as a proposal. The canvas shows that proposal with a dashed outline. Nothing is written to the page until you click **Keep**. **Undo** throws the proposal away.

You bring your own API key, and the provider charges you for each request. Save the provider, model, and key in **Settings → AI** or the AI tab. The key is [encrypted at rest](@/security.md#secrets-at-rest) and the editor only sees that a key is configured: the provider name, the model id, and a short hint. Official providers are called only on their official host, over HTTPS, after the address is checked against the egress allowlist.

A proposal is a change with `source = ai` and `status = proposed` until you keep or undo it. It can touch the blocks of the open page and nothing else, and only as far as your role allows: without the permission for the design it can write, copy a block or add a ready-made section, but not change styles. If a part of the reply does not fit, nothing is stored and the message says what was wrong. If somebody changed the same words while the model was writing, that is said as well.

A proposal that nobody decides about is discarded after 30 days.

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

The prompt route is allowed 75 seconds; other requests time out at 30. Keep or undo pending proposals before sending another if the page returns 422.
