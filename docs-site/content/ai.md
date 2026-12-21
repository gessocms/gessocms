+++
title = "AI"
description = "The AI tab proposes a change. You keep it or undo it."
+++

The AI tab is a prompt box on the right of the editor. You describe a change. The server sends the current page and your selection to the provider you configure, checks the reply, and stores it as a proposal. The canvas shows that proposal with a dashed outline. Nothing is written to the page until you click **Keep**. **Undo** throws the proposal away.

You bring your own API key. Start the server with `--secret` or `GESSO_SECRET` (at least 16 characters), then save the key in the AI tab. Without that secret the tab cannot store a key. The key is encrypted at rest and the editor only sees that a key is configured: the provider name and a short hint. Prompts go only to that provider's official host, over HTTPS, after the address is checked against the egress allowlist.

A proposal is a change with `source = ai` and `status = proposed` until you keep or undo it. Invalid model output is rejected and nothing is stored.

## Providers and models

Supported providers (official hosts only):

| Provider | Host | Default model |
| --- | --- | --- |
| `openai` | `api.openai.com` | `gpt-4o-mini` |
| `anthropic` | `api.anthropic.com` | `claude-3-5-haiku-latest` |
| `google` | `generativelanguage.googleapis.com` | `gemini-2.0-flash` |
| `mistral` | `api.mistral.ai` | `mistral-small-latest` |
| `groq` | `api.groq.com` | `llama-3.3-70b-versatile` |
| `xai` | `api.x.ai` | `grok-3-mini` |

The model is the one Gesso sends for that provider. A local Ollama daemon (or any other OpenAI-compatible loopback) is **not** on the allowlist. Production calls never go to `127.0.0.1`. `GESSO_AI_TEST_BASE_URL` is a loopback mock origin for tests only; HTTP requests cannot set it.

The prompt route is allowed 75 seconds; other requests time out at 30. Keep or undo pending proposals before sending another if the page returns 422.

The dashboard **Ask Gesso** box only sends a prompt after you pick a page and confirm in the AI panel. Selecting a page alone does not call a provider.
