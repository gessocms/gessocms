# e2e

Browser tests using [e2e](https://github.com/e2e-inc/e2e). Needs Node 24.8+.

```sh
cd e2e
npm install
npx e2e-web install chromium --with-deps
npx e2e run
```

The config starts `cargo run -p gesso-server` on an in-memory database, so you don't need to start anything first.

Rules for tests here:
- Prefer exact locators and `expect`. They need no model or key.
- If you use `agent.act`, commit its recording in `.e2e/cache/` so CI can run `npx e2e run --strict-cache` without calling a model.
- One file per feature: `editor-canvas.e2e.ts`, `auth.e2e.ts`, and so on.

Not wired into CI yet; see the "e2e in CI" issue.
