+++
title = "AI"
description = "The AI tab proposes a change. You keep it or undo it."
+++

The AI tab is a prompt box on the right of the editor. You describe a change. The server sends the current page and your selection to the provider you configured, checks the reply, and stores it as a proposal. The canvas shows that proposal with a dashed outline. Nothing is written to the page until you click **Keep**. **Undo** throws the proposal away.

You bring your own API key. Start the server with `--secret` or `GESSO_SECRET` (at least 16 characters), then save the provider, model, and key in **AI settings** or the AI tab. Without that secret the tab cannot store a key (a custom local endpoint with no key is the exception). The key is encrypted at rest and the editor only sees that a key is configured: the provider name, the model id, and a short hint. Official providers are called only on their official host, over HTTPS, after the address is checked against the egress allowlist.

A proposal is a change with `source = ai` and `status = proposed` until you keep or undo it. Invalid model output is rejected and nothing is stored.

Supported providers: `openai`, `anthropic`, `google`, `mistral`, `groq`, `xai`, and `custom` (any OpenAI-compatible endpoint such as Ollama, vLLM, OpenRouter, or LM Studio). Each provider has a current default model; you can pick a preset or type any model id. **Test connection** in AI settings sends a short ping so a bad key, host, or model fails immediately.

`custom` is HTTPS to a public address by default. Loopback and LAN (Ollama on `127.0.0.1`, vLLM on the LAN) stay blocked unless the process is started with `--allow-local-ai` or `GESSO_ALLOW_LOCAL_AI=true`. Link-local and cloud metadata addresses stay blocked even then. The API key is optional for a local server that does not need one.

The prompt route is allowed 75 seconds; other requests time out at 30. Keep or undo pending proposals before sending another if the page returns 422.

The dashboard **Ask Gesso** box only sends a prompt after you pick a page and confirm in the AI panel. Selecting a page alone does not call a provider.

`GESSO_AI_TEST_BASE_URL` is a loopback mock origin for tests. HTTP requests cannot set it.
