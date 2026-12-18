// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureOwner } from '../support/owner.ts';

test('adding a block with the page selected saves and survives reload', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Page Tester');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');

  await browser.locator('button[aria-label="New page"]').click();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Page title').fill('Notes');
  await screen.getByLabel('Page slug').fill('notes');
  await screen.getByRole('button', 'Create').tap();
  await expect(dialog).toBeHidden();
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Notes')).toBeVisible();
  await expect(screen.getByRole('combobox', 'Add block')).toBeVisible();

  await screen.getByRole('treeitem', 'page').tap();
  const pending = live.page().waitForResponse((r) => r.url().includes('/changes') && r.request().method() === 'POST');
  await browser.locator('select[aria-label="Add block"]').selectOption({ label: 'Paragraph' });
  const res = await pending;
  expect(res.status()).toBe(201);
  await expect(screen.getByRole('treeitem', 'text · Paragraph')).toBeVisible();

  await live.page().reload();
  await expect(screen.getByRole('treeitem', 'heading · Notes')).toBeVisible();
  await expect(screen.getByRole('treeitem', 'text · Paragraph')).toBeVisible();
});
