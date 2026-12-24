// Walk through every entry of the menu, and the parts behind it.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { createPage, ensureWorkspace, openScreen, uniqueSlug } from '../support/workspace.ts';

test('open Home, the editor, and every part of the workspace', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Workspace Tester');

  await browser.locator('.site-nav').getByRole('link', { name: 'Home', exact: true }).click();
  await expect(browser.locator('.home h1')).toBeVisible();

  await createPage(screen, 'Studio note', uniqueSlug('studio-note'));
  await expect(browser.locator('.shell')).toBeVisible();
  await expect(screen.getByRole('button', 'Edit')).toBeVisible();
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Studio note')).toBeVisible();
  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', 'Comments').tap();
  await expect(screen.getByRole('heading', 'Comments')).toBeVisible();
  await screen.getByRole('button', 'Close comments').tap();
  await screen.getByRole('button', 'Back to Home').tap();

  await screen.getByRole('link', 'Media').tap();
  await expect(browser.locator('h1:text-is("Media")')).toBeVisible();

  await screen.getByRole('link', 'Design').tap();
  await expect(browser.locator('h1:text-is("Colors and fonts")')).toBeVisible();
  for (const part of ['Menu and footer', 'Shared parts', 'Post layouts', 'Content types']) {
    await browser.locator(`.parts a:text-is("${part}")`).click();
    await expect(browser.locator(`h1:text-is("${part}")`)).toBeVisible();
  }

  await screen.getByRole('link', 'Settings').tap();
  await expect(browser.locator('h1:text-is("Site settings")')).toBeVisible();
  await browser.locator('.parts a:text-is("People")').click();
  await expect(browser.locator('h2:has-text("Invite a teammate")')).toBeVisible();
  await browser.locator('.parts a:text-is("Add-ons")').click();
  await expect(browser.locator('h1:text-is("Add-ons")')).toBeVisible();
  await browser.locator('.parts a:text-is("Connections")').click();
  await expect(screen.getByRole('button', 'New webhook')).toBeVisible();
  await browser.locator('.parts a:text-is("Backups")').click();
  await expect(screen.getByRole('button', 'Create and download')).toBeVisible();

  await openScreen('Forms');
  await expect(browser.locator('h1:text-is("Messages")')).toBeVisible();
  await openScreen('Calendar');
  await expect(browser.locator('h1:text-is("Calendar")')).toBeVisible();

  await openScreen('Analytics');
  await expect(browser.locator('h1:text-is("Statistics")')).toBeVisible();
  // The frame is there at once, so each part is known by what only it shows.
  for (const [tab, own] of [
    ['Your work', '.report-stats:has-text("New pages")'],
    ['Google', '.seo-page'],
    ['Speed', ':is(button:text-is("Count visits"), .traffic-rating)'],
    ['Visitors', ':is(button:text-is("Count visits"), .view-count)'],
  ]) {
    await screen.getByRole('tab', tab).tap();
    await browser.locator(`[role=tab][aria-selected=true]:text-is("${tab}")`).waitFor();
    await browser.locator(`main ${own}`).first().waitFor();
    await expect(browser.locator('h1:text-is("Statistics")')).toBeVisible();
  }
  await browser.locator('summary:text-is("Count with another service")').click();
  await screen.getByRole('button', 'Add service').tap();
  await expect(screen.getByRole('combobox', 'Service 1')).toBeVisible();
  await screen.getByRole('button', 'Remove service 1').tap();

  await browser.locator('.site-nav').getByRole('link', { name: 'Home', exact: true }).click();
  await createPage(screen, 'Review page', uniqueSlug('review-nav'));
  await screen.getByRole('button', 'Publish').tap();
  await expect(screen.getByRole('dialog', 'Put this page online')).toBeVisible();
  await screen.getByRole('button', 'Not yet').tap();
});
