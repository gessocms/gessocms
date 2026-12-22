// Walk the workspace tools that ship on main.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { createPage, ensureWorkspace, uniqueSlug } from '../support/workspace.ts';

test('open dashboard, editor, and every primary workspace tool', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Workspace Tester');

  await screen.getByRole('button', 'Overview').tap();
  await expect(browser.locator('.overview h1')).toBeVisible();

  await createPage(screen, 'Studio note', uniqueSlug('studio-note'));
  await expect(browser.locator('.shell')).toBeVisible();
  await expect(screen.getByRole('button', 'Edit')).toBeVisible();
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Studio note')).toBeVisible();
  await screen.getByRole('button', 'Comments').tap();
  await expect(screen.getByRole('heading', 'Comments')).toBeVisible();
  await screen.getByRole('button', 'Close comments').tap();
  await screen.getByRole('button', 'Dashboard').tap();

  await screen.getByRole('button', 'Collections').tap();
  await expect(browser.locator('.content-panel h2:text-is("Your collections")')).toBeVisible();

  await screen.getByRole('button', 'Calendar').tap();
  await expect(browser.locator('h1:text-is("Publishing calendar")')).toBeVisible();

  await screen.getByRole('button', 'Media').tap();
  await expect(screen.getByRole('dialog', 'Media library')).toBeVisible();
  await screen.getByRole('button', 'Close media library').tap();

  await screen.getByRole('button', 'Forms').tap();
  await expect(browser.locator('h1:text-is("Forms")')).toBeVisible();

  await screen.getByRole('button', 'Analytics').tap();
  await expect(browser.locator('h1:text-is("Publishing analytics")')).toBeVisible();
  await screen.getByRole('button', 'SEO').tap();
  await expect(browser.locator('h1:text-is("SEO")')).toBeVisible();
  await screen.getByRole('button', 'Services').tap();
  await expect(browser.locator('h1:text-is("Analytics services")')).toBeVisible();
  await screen.getByRole('button', 'Traffic & vitals').tap();
  await expect(browser.locator(':text("Page views"), :text("Collection is off")').first()).toBeVisible();

  await screen.getByRole('button', 'Inbox').tap();
  await expect(browser.locator('h1:text-is("Editorial inbox")')).toBeVisible();
  await screen.getByRole('button', 'Approvals').tap();
  await screen.getByRole('button', 'Comments').tap();

  await screen.getByRole('button', 'Team').tap();
  await expect(browser.locator('h2:has-text("Invite a teammate")')).toBeVisible();

  await screen.getByRole('button', 'Site settings').tap();
  await expect(browser.locator('h1:text-is("Settings")')).toBeVisible();
  await screen.getByRole('button', 'Webhooks').tap();
  await expect(screen.getByRole('button', 'New webhook')).toBeVisible();
  await screen.getByRole('button', 'Backups').tap();
  await expect(screen.getByRole('button', 'Create & Download Backup')).toBeVisible();

  await screen.getByRole('button', 'Plugins').tap();
  await expect(browser.locator('h1:text-is("Extensions")')).toBeVisible();
  await expect(browser.locator(':text("Reading time")').first()).toBeVisible();

  await createPage(screen, 'Review page', uniqueSlug('review-nav'));
  await screen.getByRole('button', 'Publish').tap();
  await expect(screen.getByRole('dialog', 'Pre-publish checklist')).toBeVisible();
  await screen.getByRole('button', 'Cancel').tap();
});
