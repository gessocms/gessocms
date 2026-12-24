// Walk through every entry of the menu, and the parts behind it.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { createPage, ensureWorkspace, openScreen, uniqueSlug } from '../support/workspace.ts';

test('open Home, the editor, and every part of the workspace', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Workspace Tester');

  // A page can have the same name in the lists of Home.
  await browser.locator('.site-nav a:has-text("Home")').click();
  await expect(browser.locator('.home h1')).toBeVisible();

  await createPage(screen, 'Studio note', uniqueSlug('studio-note'));
  await expect(browser.locator('.shell')).toBeVisible();
  await expect(screen.getByRole('button', 'Edit')).toBeVisible();
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Studio note')).toBeVisible();
  await screen.getByRole('button', 'Comments').tap();
  await expect(screen.getByRole('heading', 'Comments')).toBeVisible();
  await screen.getByRole('button', 'Close comments').tap();
  await screen.getByRole('button', 'Dashboard').tap();

  await screen.getByRole('link', 'Media').tap();
  await expect(browser.locator('h1:text-is("Media")')).toBeVisible();

  await screen.getByRole('link', 'Design').tap();
  await expect(browser.locator('h1:text-is("Colours and fonts")')).toBeVisible();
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
  await expect(screen.getByRole('button', 'Create & Download Backup')).toBeVisible();

  await openScreen('Forms');
  await expect(browser.locator('h1:text-is("Messages")')).toBeVisible();
  await openScreen('Calendar');
  await expect(browser.locator('h1:text-is("Calendar")')).toBeVisible();

  await openScreen('Analytics');
  await expect(browser.locator('h1:text-is("Publishing analytics")')).toBeVisible();
  await screen.getByRole('button', 'SEO').tap();
  await expect(browser.locator('h1:text-is("SEO")')).toBeVisible();
  await screen.getByRole('button', 'Services').tap();
  await expect(browser.locator('h1:text-is("Analytics services")')).toBeVisible();
  await screen.getByRole('button', 'Traffic & vitals').tap();
  await expect(browser.locator(':text("Page views"), :text("Collection is off")').first()).toBeVisible();

  await browser.locator('.site-nav a:has-text("Home")').click();
  await createPage(screen, 'Review page', uniqueSlug('review-nav'));
  await screen.getByRole('button', 'Publish').tap();
  await expect(screen.getByRole('dialog', 'Put this page online')).toBeVisible();
  await screen.getByRole('button', 'Not yet').tap();
});
