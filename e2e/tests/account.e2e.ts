// Account settings for the owner, and the viewer permission boundary.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { createPage, ensureWorkspace, openScreen, uniqueSlug } from '../support/workspace.ts';

test('edit the owner profile and list the current session', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Account Tester');
  await openScreen('Account');
  await expect(browser.locator('h1:text-is("Account")')).toBeVisible();
  await screen.getByRole('button', 'Edit profile').tap();
  await screen.getByLabel('Display name').fill('Account Tester');
  await screen.getByRole('button', 'Save changes').tap();
  await expect(browser.locator('[role=status]:has-text("Profile saved.")')).toBeVisible();
  await screen.getByRole('button', 'Back to account').tap();
  await browser.locator('.security-link:has-text("Devices")').click();
  await expect(browser.locator('.access-row em:has-text("This session")')).toBeVisible();
});

test('a viewer cannot publish, invite, or create forms', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Owner For Viewer');
  await createPage(screen, 'Viewer boundary', uniqueSlug('viewer-page'));
  await screen.getByRole('button', 'Back to Home').tap();
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const owner = live.page();
  const browser = live.context().browser();
  if (!browser) throw new Error('no browser for the viewer');
  const context = await browser.newContext();
  try {
    const viewer = await context.newPage();
    const click = (name: string) => owner.getByRole('button', { name, exact: true }).click();
    if (await owner.locator('.shell').isVisible().catch(() => false)) await click('Back to Home');
    await openScreen('Team', owner);
    await owner.getByLabel('Invite role').selectOption('viewer');
    await click('Create invite link');
    await viewer.goto(await owner.getByLabel('Invitation link').inputValue());
    await viewer.getByLabel('Your name').fill('Read Only');
    await viewer.getByLabel('Email').fill('viewer@gesso.test');
    await viewer.getByLabel('New password').fill('e2e-viewer-pass1');
    await viewer.getByLabel('Confirm password').fill('e2e-viewer-pass1');
    await viewer.getByRole('button', { name: 'Create account' }).click();
    await viewer.getByRole('button', { name: 'I’ve saved my key' }).click();
    await viewer.locator('.site-nav').getByRole('link', { name: 'Pages', exact: true }).waitFor();
    expect(await viewer.locator('.site-nav').getByRole('link', { name: /^(Media|Messages|Settings|Design)/ }).count()).toBe(0);
    await openScreen('Forms', viewer);
    expect(await viewer.getByRole('button', { name: 'New form', exact: true }).count()).toBe(0);
    await viewer.locator('.site-nav').getByRole('link', { name: 'Pages', exact: true }).click();
    await viewer.getByLabel('Search pages').fill('Viewer boundary');
    const card = viewer.locator('.page-card:has-text("Viewer boundary") a').first();
    await card.waitFor();
    await card.click();
    await viewer.locator('.shell').waitFor();
    await viewer.locator('.edit-status').getByText('Draft', { exact: true }).waitFor();
    // Nothing is offered that the server would refuse.
    expect(await viewer.getByRole('button', { name: /^(Publish|Send for review|Build|Add a section)/ }).count()).toBe(0);
  } finally {
    await context.close();
  }
});
