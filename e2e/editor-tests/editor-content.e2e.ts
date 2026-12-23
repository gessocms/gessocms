// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('the content tab beside a page leads to the collections', async ({ app, browser }) => {
  await app.open('/#content');
  await expect(browser.locator('a.content-link:has-text("Posts")')).toBeVisible();
  expect(await browser.locator('a.content-link:has-text("Posts")').getAttribute('href')).toContain('?collection=');
});
