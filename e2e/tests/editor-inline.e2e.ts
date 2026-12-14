// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';

test('inline heading edit persists through undo', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Inline Tester');

  await browser.locator('button[aria-label="New page"]').click();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Page title').fill('Inline');
  await screen.getByLabel('Page slug').fill('inline-qa');
  await screen.getByRole('button', 'Create').tap();
  await expect(dialog).toBeHidden();

  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  const heading = frame.getByRole('heading', 'Inline');
  await expect(heading).toBeVisible();
  await heading.dblclick();
  await heading.fill('Edited inline');
  await frame.locator('[contenteditable]').press('Enter');
  await expect(screen.getByRole('treeitem', 'heading · Edited inline')).toBeVisible();

  await screen.getByRole('button', 'Undo').tap();
  await expect(screen.getByRole('treeitem', 'heading · Inline')).toBeVisible();
  await expect(frame.getByRole('heading', 'Inline')).toBeVisible();
});
