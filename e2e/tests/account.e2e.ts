// Account settings for the owner, and the viewer permission boundary.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { AUTHENTICATOR, E2E_PASSWORD } from '../support/owner.ts';
import { engine } from '../support/engine.ts';
import { createPage, ensureWorkspace, uniqueSlug } from '../support/workspace.ts';

test('edit the owner profile and list the current session', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Account Tester');
  await browser.locator('.nav-bottom button[aria-label="Account"]').click();
  await expect(screen.getByRole('dialog', 'Account settings')).toBeVisible();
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
  await screen.getByRole('button', 'Dashboard').tap();
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const owner = live.page();
  const browser = live.context().browser();
  if (!browser) throw new Error('no browser for the viewer');
  const context = await browser.newContext();
  try {
    const viewer = await context.newPage();
    const cdp = await context.newCDPSession(viewer);
    await cdp.send('WebAuthn.enable');
    await cdp.send('WebAuthn.addVirtualAuthenticator', { options: AUTHENTICATOR });
    const click = (name: string) => owner.getByRole('button', { name, exact: true }).click();
    if (await owner.locator('.shell').isVisible().catch(() => false)) await click('Dashboard');
    await click('Team');
    await owner.getByLabel('Invite role').selectOption('viewer');
    await click('Create invite link');
    await viewer.goto(await owner.getByLabel('Invitation link').inputValue());
    await viewer.getByLabel('Your name').fill('Read Only');
    await viewer.getByLabel('New password').fill(E2E_PASSWORD);
    await viewer.getByLabel('Confirm password').fill(E2E_PASSWORD);
    await viewer.getByRole('button', { name: 'Create account' }).click();
    await viewer.getByRole('button', { name: /saved my key/i }).click();
    await viewer.getByRole('button', { name: 'Media', exact: true }).waitFor();
    expect(await viewer.getByRole('button', { name: 'Team', exact: true }).count()).toBe(0);
    await viewer.getByRole('button', { name: 'Forms', exact: true }).click();
    expect(await viewer.getByRole('button', { name: 'New form', exact: true }).count()).toBe(0);
    await viewer.getByRole('button', { name: 'Pages', exact: true }).click();
    await viewer.getByLabel('Search pages').fill('Viewer boundary');
    const card = viewer.locator('.page-card:has-text("Viewer boundary") a').first();
    await card.waitFor();
    await card.click();
    await viewer.locator('.shell').waitFor();
    const publish = viewer.getByRole('button', { name: /^Publish/ });
    await publish.waitFor({ state: 'visible' });
    expect(await publish.isDisabled()).toBe(true);
  } finally {
    await context.close();
  }
});
