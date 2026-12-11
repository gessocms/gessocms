// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// A fresh database has no pages. This creates one from the editor and publishes
// it with the top-bar Publish button.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';

test('create a new page and publish it from the top bar', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Page Tester');

  await browser.locator('button[aria-label="New page"]').click();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Page title').fill('About');
  await screen.getByLabel('Page slug').fill('about');
  await screen.getByRole('button', 'Create').tap();
  await expect(dialog).toBeHidden();

  await expect(screen.getByRole('treeitem', 'heading · About')).toBeVisible();

  await screen.getByRole('button', 'Publish').tap();
  const again = screen.getByRole('button', 'Publish changes');
  await expect(again).toBeVisible();
  await expect(again).toHaveAttribute('aria-pressed', 'true');
  await expect(screen.getByRole('button', 'Unpublish')).toBeVisible();
});
