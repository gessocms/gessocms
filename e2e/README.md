# e2e

Browser tests using [e2e](https://github.com/e2e-inc/e2e). Needs Node 24.8+.

```sh
cd e2e
npm install
npx e2e-web install chromium --with-deps
npx e2e run
```

The config starts `cargo run -p gesso` on a fresh SQLite database in the system temporary directory, so you don't need to start anything first. The server embeds `editor/dist` at compile time, so run `npm ci && npm run build` in `editor/` first when a test drives the real editor (`media.e2e.ts` does). The app URL is `http://localhost:4898`.

Signing in: a test that needs a session creates the owner through the first-run email/password flow (`owner@gesso.test`). Account tests cover profile, sessions, and the viewer role. The test server uses a separate port and data directory to avoid reusing your development workspace.

Rules for tests here:
- Prefer exact locators and `expect`. They need no model or key.
- If you use `agent.act`, commit its recording in `.e2e/cache/` so CI can run `npx e2e run --strict-cache` without calling a model.
- One file per feature: `editor-canvas.e2e.ts`, `auth.e2e.ts`, and so on.

Production journeys on `main` (setup, workspace navigation, publish + SEO, hosted forms, account, viewer, responsive) live in `tests/setup.e2e.ts`, `tests/workspace.e2e.ts`, `tests/publish-journey.e2e.ts`, `tests/forms.e2e.ts`, `tests/account.e2e.ts`, and `tests/responsive.e2e.ts`.

`tests/canvas-parity.e2e.ts` and `tests/collection-list.e2e.ts` start a server of their own for each site, because a starter can only be chosen for a new one. They use the binary in `GESSO_BIN`, or `target/debug/gesso`.

`tests/sign-in-brush.e2e.ts` also starts a server of its own, for setup, a wrong password, sign-in, two-step enrolment, reduced motion and a slow script with a new browser each. It replaces `brush.js` by one that writes down everything it is told, and checks that nothing typed is in there.

`tests/locations.e2e.ts` starts a server of its own for each test, with the starter for a chain: head office changes a price at all shops, looks at real pages before, takes it back, brings a phone number from a table and tries a layout at one shop; somebody of one shop writes a notice and asks for a service on a phone; a visitor finds a shop; and the screens have room for their texts in every language.

`tests/demo.e2e.ts` starts `gesso --demo` for each of three widths: one click, a price is changed and published, a stranger does not see it, nothing is asked of another site, and nothing lies over the bar.

`tests/brand-network.e2e.ts` starts two servers, a head office and a location: an invitation, what is shared, a missing value, one change in two clicks, a service that is off at one location and its request, what is fixed, taking back and leaving.

`tests/host.e2e.ts` starts servers of its own too: two empty ones for a site that moves there and back, and one with a mail server on this computer for a forgotten password, a helper from support and a closed site.

`tests/screens.e2e.ts` opens every dashboard and settings screen at 390, 768 and 1440 px and checks contrast, headings, names of controls, overflow and console errors (`support/screen-check.ts`), and runs axe on it (`support/axe.ts`). It takes the screens from `editor/src/pages/tabs.ts`, so a new one is checked without a change here. The other tests in the file cover what happens to typed input, refused values, page names and addresses, reviews and alt text.

`tests/frame.e2e.ts` holds the menu of each role, where old addresses lead, the first run, and the screens of a working day in light and dark. `tests/jobs.e2e.ts` does what people come for, with a mouse and with the keyboard alone, at 1440 and at 390 px, and fails when a job takes more actions than it may. An action is one click, one entry or one choice. Lower a number there when a job gets shorter.

`tests/design-rights.e2e.ts` is somebody who writes and may not change the design. It uses every tool on the canvas, pastes every block of a starter into another page and adds every block and section on offer: nothing the editor offers may be refused by the server afterwards. A new tool, block or section is tried there by itself.

A screen with unsaved input asks before it is left. In a test, answer with `browser.onDialog`, or empty the field first.

CI runs both browser configurations against the built editor. It divides the test files into four parts that take about as long as one another, by the times in `seconds.json` (`node parts.mjs 2/4` prints one part). A new file needs no entry there. When one part takes much longer than the others, bring the times up to date from the logs.
