// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureOwner } from '../support/owner.ts';

type Live = ReturnType<NonNullable<ReturnType<typeof surfaceOf>>['page']>;

function livePage(): Live {
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  return live.page();
}

const canvas = (page: Live) => page.frameLocator('iframe[title="Page canvas"]');
const status = (page: Live, text: string) => page.locator('.save-state').getByText(text, { exact: true }).waitFor();
const heading = (page: Live, text: string) =>
  canvas(page).getByRole('heading', { name: text, exact: true }).waitFor();

async function newPage(page: Live, title: string, slug: string) {
  await page.getByRole('button', { name: 'New page', exact: true }).click();
  await page.getByLabel('Page title').fill(title);
  await page.getByLabel('Page slug').fill(slug);
  await page.getByRole('button', { name: 'Create', exact: true }).click();
  await heading(page, title);
}

/** Replace the heading, and leave the cursor in it. */
async function type(page: Live, from: string, to: string) {
  await canvas(page).getByRole('heading', { name: from, exact: true }).dblclick();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type(to, { delay: 20 });
}

test('typing on the canvas is saved without Enter, kept offline, and undone in one step', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Saving Tester');
  const page = livePage();
  await browser.onDialog('accept');
  await newPage(page, 'Autosave', 'autosave-qa');
  let sent = 0;
  page.on('request', (r) => {
    if (r.method() === 'POST' && r.url().endsWith('/changes')) sent += 1;
  });

  const saved = page.waitForResponse((r) => r.url().endsWith('/changes') && r.ok());
  await type(page, 'Autosave', 'Salt & pepper');
  await saved;
  await status(page, 'Saved');
  expect(sent).toBe(1);
  await page.reload();
  await heading(page, 'Salt & pepper');

  await page.route('**/changes', (route) => route.abort());
  await type(page, 'Salt & pepper', 'Typed offline');
  await status(page, 'Offline, will retry');
  await page.reload();
  await heading(page, 'Typed offline');
  await page.unroute('**/changes');
  await status(page, 'Saved');
  await page.reload();
  await heading(page, 'Typed offline');

  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await heading(page, 'Salt & pepper');
  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await heading(page, 'Autosave');
});

test('two tabs combine their edits and ask when they clash', async ({ app, screen }) => {
  await ensureOwner(app, screen, 'Clash Tester');
  const one = livePage();
  await newPage(one, 'Shared', 'shared-qa');
  const two = await one.context().newPage();
  try {
    await two.goto(one.url());
    await heading(two, 'Shared');
    await one.locator('.people[aria-label="Also here: You, in another tab"]').waitFor();

    await type(one, 'Shared', 'From tab one');
    await one.keyboard.press('Enter');
    await heading(two, 'From tab one');

    // Tab two stops hearing about changes, then edits the same words.
    await two.route(/\/api\/editor\/pages\//, (route) => route.abort());
    await type(one, 'From tab one', 'One again');
    await one.keyboard.press('Enter');
    await status(one, 'Saved');
    await type(two, 'From tab one', 'Two as well');
    await two.keyboard.press('Enter');
    const ask = two.getByRole('alert', { name: 'Edits not saved' });
    await ask.getByText('One again', { exact: true }).waitFor();
    await ask.getByText('Two as well', { exact: true }).waitFor();
    await heading(one, 'One again');

    await two.unroute(/\/api\/editor\/pages\//);
    await ask.getByRole('button', { name: 'Keep mine' }).click();
    await status(two, 'Saved');
    await heading(one, 'Two as well');
  } finally {
    await two.close();
  }
});

test('text typed just before the tab goes away is kept', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Leaving Tester');
  const page = livePage();
  await browser.onDialog('accept');
  await newPage(page, 'Leaving', 'leaving-qa');
  const { href } = new URL(page.url());

  // Steady typing, and gone with the last key.
  await type(page, 'Leaving', 'Typed and then reloaded at once');
  await page.reload();
  await heading(page, 'Typed and then reloaded at once');
  await status(page, 'Saved');

  // A tab that is killed gets no chance to say or send anything.
  await page.route('**/changes', (route) => route.abort());
  await type(page, 'Typed and then reloaded at once', 'Typed in a tab that was killed');
  const next = await page.context().newPage();
  try {
    await page.close();
    await next.goto(href);
    await heading(next, 'Typed in a tab that was killed');
    await status(next, 'Saved');
  } finally {
    await next.close();
  }
});
