// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('Content pages are selectable and survive reload and back', async ({ app, screen, browser }) => {
  await app.open('/#design');
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.')).toBeVisible();

  await screen.getByRole('tab', 'Content').tap();
  await screen.getByRole('button', 'About us').tap();
  await expect(screen.getByRole('treeitem', 'heading · About us')).toBeVisible();
  await expect
    .poll(() => browser.evaluate(() => location.search))
    .toContain('page=page_about');

  await browser.reload();
  await expect(screen.getByRole('treeitem', 'heading · About us')).toBeVisible();
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'About us')).toBeVisible();

  await screen.getByRole('tab', 'Content').tap();
  await screen.getByRole('button', 'Home').tap();
  await expect(screen.getByRole('treeitem', 'heading · Make something quiet.')).toBeVisible();

  await browser.evaluate(() => history.back());
  await expect(screen.getByRole('treeitem', 'heading · About us')).toBeVisible();
});
