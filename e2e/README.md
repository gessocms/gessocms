# e2e

Browser tests using [e2e](https://github.com/e2e-inc/e2e). Needs Node 24.8+.

```sh
cd e2e
npm install
npx e2e-web install chromium --with-deps
npx e2e run
```

The config starts `cargo run -p gesso-server` on a fresh SQLite database in the system temporary directory, so you don't need to start anything first. The server embeds `editor/dist` at compile time, so run `npm ci && npm run build` in `editor/` first when a test drives the real editor (`media.e2e.ts` does). The app URL is `http://localhost:4898`.

Signing in: a test that needs a session creates the owner through the first-run email/password flow (`owner@gesso.test`). Account tests cover profile, sessions, and the viewer role. The test server uses a separate port and data directory to avoid reusing your development workspace.

Rules for tests here:
- Prefer exact locators and `expect`. They need no model or key.
- If you use `agent.act`, commit its recording in `.e2e/cache/` so CI can run `npx e2e run --strict-cache` without calling a model.
- One file per feature: `editor-canvas.e2e.ts`, `auth.e2e.ts`, and so on.

Production journeys on `main` (setup, workspace navigation, publish + SEO, hosted forms, account, viewer, responsive) live in `tests/setup.e2e.ts`, `tests/workspace.e2e.ts`, `tests/publish-journey.e2e.ts`, `tests/forms.e2e.ts`, `tests/account.e2e.ts`, and `tests/responsive.e2e.ts`.

`tests/canvas-parity.e2e.ts` and `tests/collection-list.e2e.ts` start a server of their own for each site, because a starter can only be chosen for a new one. They use the binary in `GESSO_BIN`, or `target/debug/gesso`.

CI runs both browser configurations against the built editor.
