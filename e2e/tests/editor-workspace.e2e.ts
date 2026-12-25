// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureWorkspace } from '../support/workspace.ts';

type Live = ReturnType<NonNullable<ReturnType<typeof surfaceOf>>['page']>;

function livePage(): Live {
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  return live.page();
}

const canvas = (page: Live) => page.frameLocator('iframe[title="Page canvas"]');
const button = (page: Live, name: string) => page.getByRole('button', { name, exact: true });

async function newPage(page: Live, title: string, slug: string) {
  await button(page, 'New page').click();
  await page.getByLabel('Page title').fill(title);
  await page.getByLabel('Page address').fill(slug);
  await button(page, 'Create').click();
  await canvas(page).getByRole('heading', { name: title, exact: true }).waitFor();
}

async function until(what: string, ok: () => Promise<boolean>) {
  for (const end = Date.now() + 5000; Date.now() < end; ) {
    if (await ok()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`never happened: ${what}`);
}

test('what is added or selected comes into view on the canvas and in Layers', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'View Tester');
  const page = livePage();
  await newPage(page, 'Long page', 'long-page-qa');
  await button(page, 'Build').click();
  const add = page.getByLabel('Add block');
  const frame = await (await page.locator('iframe[title="Page canvas"]').elementHandle())?.contentFrame();
  if (!frame) throw new Error('no canvas');
  const rowShown = () =>
    page.locator('.layers-panel').evaluate((panel) => {
      const row = panel.querySelector('.layer[aria-selected=true]')?.getBoundingClientRect();
      const bar = panel.querySelector('.layers-tools')!.getBoundingClientRect();
      return !!row && row.top >= bar.bottom && row.bottom <= Math.min(innerHeight, panel.getBoundingClientRect().bottom);
    });
  const blockShown = async () => {
    const id = await page.locator('.layer[aria-selected=true]').getAttribute('data-layer-id');
    return frame.evaluate((node) => {
      const box = document.querySelector(`[data-node-id="${node}"]`)?.getBoundingClientRect();
      return !!box && box.top >= 0 && box.bottom <= innerHeight;
    }, id);
  };

  for (let i = 0; i < 12; i++) await add.selectOption('section');
  for (let i = 0; i < 12; i++) await add.selectOption('text');
  await until('the new row is in view', rowShown);
  await until('the new block is in view', blockShown);
  expect(await frame.evaluate(() => scrollY > 0)).toBe(true);
  // Only the page scrolls, not the box that holds the canvas.
  expect(await page.locator('.canvas-fit').evaluate((box) => box.scrollTop)).toBe(0);

  // The bar with Add and Remove stays, so the next block needs no scrolling.
  await page.getByRole('treeitem', { name: 'heading · Long page' }).click();
  await until('the first block is in view', blockShown);
  await page.locator('.layers-panel').hover();
  await page.mouse.wheel(0, 4000);
  await canvas(page).getByRole('heading', { name: 'Long page', exact: true }).click();
  await page.keyboard.press('Escape');
  await page.locator('.layers-panel').evaluate((panel) => panel.scrollTo(0, 9999));
  expect((await add.boundingBox())!.y).toBeGreaterThan((await page.locator('.topbar').boundingBox())!.height - 1);

  // A click on the canvas finds the row, also in a branch that was closed.
  const section = page.locator('.layer[aria-level="2"]').last();
  await section.getByRole('button', { name: 'Collapse' }).click();
  await page.getByRole('treeitem', { name: 'heading · Long page' }).click();
  expect(await page.locator('.layer').filter({ hasText: 'Paragraph' }).count()).toBe(0);
  await canvas(page).getByText('Paragraph', { exact: true }).last().click();
  await until('the row of the clicked block is in view', rowShown);
  await until('the clicked block is the selected row', async () =>
    (await page.locator('.layer[aria-selected=true]').innerText()).includes('Paragraph'),
  );
});

test('versions open from the keyboard, say when and by whom, and give focus back', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Version Tester');
  const page = livePage();
  await newPage(page, 'Versioned', 'versioned-qa');
  const focused = () => page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent);
  const choose = async (name: string) => {
    await button(page, 'Menu').focus();
    await page.keyboard.press('Enter');
    await button(page, name).waitFor();
    for (let i = 0; i < 24 && (await focused()) !== name; i++) await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
  };

  // The tests share one owner, and one of them changes the display name.
  const shownName = () => page.evaluate(async () => (await (await fetch('/api/auth/account')).json()).displayName as string);
  const before = await shownName();
  await choose('History');
  const dialog = page.getByRole('dialog', { name: 'History' });
  await dialog.getByText('No versions yet').waitFor();
  await dialog.getByLabel('Keep the draft as it is now').focus();
  await page.keyboard.type('Before launch');
  await page.keyboard.press('Enter');
  const row = dialog.getByRole('option').filter({ hasText: 'Before launch' });
  await row.waitFor();
  const said = await row.innerText();
  expect([before, await shownName()].some((name) => !!name && said.includes(name))).toBe(true);
  expect(said).toMatch(/\d:\d\d/);

  // Tab never reaches what is behind the dialog.
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => !document.activeElement?.closest('.topbar > *, aside, main') || !!document.activeElement.closest('dialog'))).toBe(true);
  }
  await page.keyboard.press('Escape');
  await dialog.waitFor({ state: 'hidden' });
  expect(await focused()).toBe('Menu');

  for (const [entry, title] of [['Media', 'Media library'], ['New page', 'New page'], ['Account', 'Account']]) {
    await choose(entry);
    const opened = page.getByRole('dialog', { name: title });
    await opened.waitFor();
    await page.keyboard.press('Escape');
    await opened.waitFor({ state: 'hidden' });
    expect(await focused()).toBe('Menu');
  }
});

test('the editor bar keeps its shape on a phone, and its buttons keep their place', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Bar Tester');
  const page = livePage();
  await page.setViewportSize({ width: 1280, height: 800 });
  await newPage(page, 'Bar', 'bar-qa');
  await page.locator('.save-state').getByText('Saved', { exact: true }).waitFor();
  const places = () => page.locator('.topbar .history button, .editor-mode button').evaluateAll((all) => all.map((b) => b.getBoundingClientRect().x));
  const before = await places();
  expect(before.length).toBe(4);

  // An edit that is not saved, on a page with a published version: the longest texts there are.
  await button(page, 'Publish').click();
  await page.locator('.publish-panel .panel-foot .g-button--primary').click();
  await page.locator('.edit-status').getByText('Live', { exact: true }).waitFor();
  expect(await places()).toEqual(before);
  const done = page.getByRole('button', { name: 'Close dialog' });
  if (await done.isVisible()) await done.click();
  await page.route('**/changes', (route) => route.abort());
  await button(page, 'Build').click();
  await page.getByLabel('Add block').selectOption('button');
  await page.locator('.save-state').getByText('Offline, will retry', { exact: true }).waitFor();
  await button(page, 'Publish').waitFor();
  expect(await places()).toEqual(before);

  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 800 });
    const names = ['Back to Home', 'Publish', 'Menu', 'Undo', 'Redo', 'Layers', 'Page', 'Inspector'];
    const boxes = await Promise.all(names.map((n) => button(page, n).boundingBox()));
    // The way out and what goes on with the page at the top, and what a thumb needs at the bottom.
    const rows: { y: number; names: string[] }[] = [];
    boxes.forEach((b, i) => {
      const y = b!.y + b!.height / 2;
      const row = rows.find((one) => Math.abs(one.y - y) < 8);
      if (row) row.names.push(names[i]!);
      else rows.push({ y, names: [names[i]!] });
    });
    expect(rows.map((row) => row.names)).toEqual([['Back to Home', 'Publish', 'Menu'], ['Undo', 'Redo', 'Layers', 'Page', 'Inspector']]);
    expect(rows[0]!.y < 60 && rows[1]!.y > 740).toBe(true);
    expect(Math.max(...boxes.map((b) => b!.x + b!.width)) <= width).toBe(true);
  }

  await page.setViewportSize({ width: 390, height: 800 });
  await button(page, 'Menu').click();
  const tablet = page.locator('.action-list').getByRole('button', { name: 'Tablet (768px)', exact: true });
  await tablet.click();
  expect(await tablet.getAttribute('aria-pressed')).toBe('true');
  expect(await page.locator('.action-list').getByRole('button', { name: 'Comments', exact: true }).isVisible()).toBe(true);
  await page.keyboard.press('Escape');

  // The panels start below the bar.
  await button(page, 'Inspector').click();
  // AI has a tab for whoever has entered a key. assist.e2e.ts looks for it without and with one: here
  // another test may have entered a key for the same person.
  await page.getByRole('tab', { name: 'Pages', exact: true }).click();
  await page.getByRole('tab', { name: 'Design', exact: true }).click();
  await page.unroute('**/changes');
  // A phone has no room for the word. It says only what is wrong.
  await page.locator('.save-state[data-state=saved]').waitFor({ state: 'attached' });
});

test('the fields of a block look the same in Edit and Build', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Field Tester');
  const page = livePage();
  await newPage(page, 'Fields', 'fields-qa');
  await button(page, 'Build').click();
  await page.getByLabel('Add block').selectOption('button');
  const look = () =>
    page.locator('.d-sec').first().locator('.d-row :is(input, select, textarea)').evaluateAll((all) =>
      all.map((field) => {
        const { borderTopStyle, borderTopWidth, borderRadius, color } = getComputedStyle(field);
        return [borderTopStyle, borderTopWidth, borderRadius === '0px', color].join();
      }),
    );
  await page.getByLabel('Leads to').waitFor();
  const [wanted] = await look();
  expect(wanted.startsWith('solid,1px,false')).toBe(true);
  for (const [mode, label, kind] of [['Edit', 'Leads to', 'button'], ['Edit', 'Text', 'text'], ['Build', 'Text', 'text']]) {
    if (kind === 'text' && mode === 'Edit') {
      await button(page, 'Build').click();
      await page.getByLabel('Add block').selectOption('text');
    }
    await button(page, mode).click();
    await page.getByLabel(label, { exact: true }).first().waitFor();
    expect([...new Set(await look())]).toEqual([wanted]);
  }
});
