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
    await expect(browser.locator('label.starter.north-studio input')).toBeChecked();
    await browser.locator('label.starter.journal').click();
    await expect(browser.locator('label.starter.journal input')).toBeChecked();
    await screen.getByRole('button', 'Create site').tap();
    await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', { name: 'Notes on slow work' })).toBeVisible();
    await screen.getByRole('button', 'Dashboard').tap();
  } else if (await ui.locator('.shell').isVisible().catch(() => false)) {
    await screen.getByRole('button', 'Dashboard').tap();
  }
  await expect(browser.locator('.dashboard')).toBeVisible();
  await createPage(screen, 'Home', uniqueSlug('setup-home'));
  await screen.getByRole('button', 'Dashboard').tap();
  await screen.getByRole('button', 'Pages').tap();
  await expect(screen.getByLabel('Search pages')).toBeVisible();
  await screen.getByLabel('Search pages').fill('Home');
  await expect(browser.locator('.page-card:has-text("Home")').first()).toBeVisible();
});
