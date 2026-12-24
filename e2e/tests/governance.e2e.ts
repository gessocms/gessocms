// A contributor prepares a page, an owner approves it, and the audit log has both.
// The site-wide approval rule is covered in the server tests: this server is
// shared, and the rule would stop other specs from publishing.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureWorkspace, uniqueSlug } from '../support/workspace.ts';

test('a contributor submits a page that an owner approves and publishes', async ({ app, screen, browser: web }) => {
  await ensureWorkspace(app, screen, 'Site Owner');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const owner = live.page();
  const browser = live.context().browser();
  if (!browser) throw new Error('no browser for the contributor');
  const context = await browser.newContext();
  const title = 'Opening hours';
  const slug = uniqueSlug('opening-hours');
  try {
    const writer = await context.newPage();
    await owner.getByRole('button', { name: 'Team', exact: true }).click();
    await owner.getByLabel('Invite role').selectOption('contributor');
    await owner.getByRole('button', { name: 'Create invite link', exact: true }).click();
    await writer.goto(await owner.getByLabel('Invitation link').inputValue());
    await writer.getByLabel('Your name').fill('Cora Writer');
    await writer.getByLabel('Email').fill('contributor@gesso.test');
    await writer.getByLabel('New password').fill('e2e-writer-pass1');
    await writer.getByLabel('Confirm password').fill('e2e-writer-pass1');
    await writer.getByRole('button', { name: 'Create account' }).click();
    await writer.getByRole('button', { name: 'I’ve saved my key' }).click();
    await writer.getByRole('button', { name: 'Media', exact: true }).waitFor();
    expect(await writer.getByRole('button', { name: 'Team', exact: true }).count()).toBe(0);

    await writer.getByRole('button', { name: 'New page', exact: true }).click();
    await writer.locator('.layout-options .article').click();
    await writer.getByLabel('Page title').fill(title);
    await writer.getByLabel('Page slug').fill(slug);
    await writer.getByRole('button', { name: 'Create', exact: true }).click();
    await writer.getByRole('button', { name: 'Send for review', exact: true }).click();
    const review = writer.locator('.editorial-review');
    await review.locator('textarea').fill('New winter hours.');
    await review.getByRole('button', { name: 'Send for review', exact: true }).click();
    await review.getByText('Waiting for review').waitFor();
    expect(await writer.getByRole('button', { name: /^Publish/ }).count()).toBe(0);
    expect(await writer.getByRole('button', { name: 'Approve', exact: true }).count()).toBe(0);

    // The invitation link is on screen once, so leaving it uncopied asks first.
    const answer = await web.onDialog('accept');
    await owner.goto(`${new URL(writer.url()).origin}/editor/${new URL(writer.url()).search}`);
    await answer();
    await owner.getByRole('button', { name: /^Publish/ }).first().click();
    await owner.locator('.editorial-review blockquote:text-is("New winter hours.")').waitFor();
    await owner.getByRole('button', { name: 'Approve', exact: true }).click();
    await owner.getByText('Sent by Cora Writer · Looked at by').waitFor();
    await owner.locator('.publish-panel .panel-foot .g-button--primary').click();
    await owner.locator('.edit-status').getByText('Live', { exact: true }).waitFor();

    await owner.goto(`${new URL(owner.url()).origin}/editor/`);
    await owner.getByRole('button', { name: 'Site settings', exact: true }).click();
    await owner.getByRole('button', { name: 'Audit log', exact: true }).click();
    await owner.getByLabel('Category').selectOption('reviews');
    const rows = owner.locator('table tbody tr').filter({ hasText: title });
    await rows.filter({ has: owner.locator('[title="page.publish"]') }).waitFor({ state: 'detached' });
    await rows.filter({ has: owner.locator('[title="page.approval.submit"]'), hasText: 'Cora Writer' }).waitFor();
    await rows.filter({ has: owner.locator('[title="page.approval.approve"]') }).waitFor();
  } finally {
    await context.close();
  }
});
