+++
title = "AI"
description = "The AI tab proposes a change. You keep it or undo it."
+++

The AI tab is a prompt box on the right of the editor. You describe a change. The server sends the current page and your selection to the provider you configured, checks the reply, and stores it as a proposal. The canvas shows that proposal with a dashed outline. Nothing is written to the page until you click **Keep**. **Undo** throws the proposal away.

You bring your own API key. Start the server with `--secret` or `GESSO_SECRET` (at least 16 characters), then save the key in the AI tab. Without that secret the tab cannot store a key. The key is encrypted at rest and the editor only sees that a key is configured: the provider name and a short hint. Prompts go only to that provider's official host, over HTTPS, after the address is checked against the egress allowlist.

A proposal is a change with `source = ai` and `status = proposed` until you keep or undo it. Invalid model output is rejected and nothing is stored.
