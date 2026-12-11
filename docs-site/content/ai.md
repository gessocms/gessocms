+++
title = "AI"
description = "The AI tab. Calling a provider is not shipped yet."
+++

The AI tab is a prompt box on the right of the editor. You describe a change; the idea is that the model proposes a patch, and you keep it or undo it. It should never apply a change on its own.

<span class="planned">Coming soon.</span> Send is disabled. There is no provider call, no key field, and no proposal in the change log yet.

When it ships:

- You bring your own API key. It stays on your server. Nothing is sent to a Gesso-hosted proxy.
- Prompts go only to the host you configured (egress allowlist).
- A proposal is a change with `source = ai` and `status = proposed` until you keep or undo it.
