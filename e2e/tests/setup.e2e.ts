// First-run: owner email/password account, starter template, then the searchable dashboard.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';
import { createPage, uniqueSlug, workspacePage } from '../support/workspace.ts';

test('create the owner, a starter site, and search the dashboard', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Setup Tester');
  const ui = workspacePage();
  const firstSite = ui.getByRole('heading', { name: 'Create your first site' });
  if (await firstSite.isVisible().catch(() => false)) {
    await screen.getByLabel('Site name').fill('North Studio');
    await screen.getByRole('button', 'More starting points').tap();
    // The button is gone, and the first of the new ones has its place.
    await expect(browser.locator('label.starter input:focus')).toHaveCount(1);
    await browser.locator('label.starter.journal').click();
    await expect(browser.locator('label.starter.journal input')).toBeChecked();
    await screen.getByRole('button', 'Create site').tap();
    await expect(browser.locator('h2:text-is("Put your site online")')).toBeVisible();
  } else if (await ui.locator('.shell').isVisible().catch(() => false)) {
    await screen.getByRole('button', 'Back to Home').tap();
  }
  await expect(browser.locator('.dashboard')).toBeVisible();
  await createPage(screen, 'Home', uniqueSlug('setup-home'));
  await screen.getByRole('button', 'Back to Home').tap();
  await screen.getByRole('link', 'Pages').tap();
  await expect(screen.getByLabel('Search pages')).toBeVisible();
  await screen.getByLabel('Search pages').fill('Home');
  await expect(browser.locator('.page-card:has-text("Home")').first()).toBeVisible();
});
