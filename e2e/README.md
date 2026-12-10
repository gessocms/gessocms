# e2e

Browser tests using [e2e](https://github.com/e2e-inc/e2e). Needs Node 24.8+.

```sh
cd e2e
npm install
npx e2e-web install chromium --with-deps
npx e2e run
```

The config starts `cargo run -p gesso-server` on an in-memory database, so you don't need to start anything first. The server embeds `editor/dist` at compile time, so run `npm ci && npm run build` in `editor/` first when a test drives the real editor (`media.e2e.ts` does). The app URL is `http://localhost:4848`, not `127.0.0.1`: passkeys are bound to the server's default origin and RP ID.

Signing in: the server has no password login, so a test that needs a session creates the owner through the first-run passkey flow, using Chromium's virtual authenticator (see `tests/media.e2e.ts`). It needs a fresh server, so don't run it against one that already has an owner (`reuseExisting` will reuse one that is still running).

Rules for tests here:
- Prefer exact locators and `expect`. They need no model or key.
- If you use `agent.act`, commit its recording in `.e2e/cache/` so CI can run `npx e2e run --strict-cache` without calling a model.
- One file per feature: `editor-canvas.e2e.ts`, `auth.e2e.ts`, and so on.

Not wired into CI yet; see the "e2e in CI" issue.
