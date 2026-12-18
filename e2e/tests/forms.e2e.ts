// Create a hosted form, submit it anonymously, then read the reply in the workspace.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, workspacePage } from '../support/workspace.ts';

test('submit a hosted form and see the response in the workspace', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Forms Tester');
  await screen.getByRole('button', 'Forms').tap();
  await expect(browser.locator('h1:text-is("Forms")')).toBeVisible();
  await screen.getByRole('button', 'New form').tap();
  await screen.getByLabel('Form name').fill('Studio enquiry');
  await screen.getByLabel('Label').fill('Message');
  await screen.getByRole('button', 'Create form').tap();
  await expect(browser.locator('main :text("Studio enquiry")').first()).toBeVisible();

  const href = await browser
    .locator('.site-forms-row:has-text("Studio enquiry") a:text-is("Open form")')
    .getAttribute('href');
  expect(href).toMatch(/\/forms\//);
  const formUrl = new URL(href ?? '', process.env.APP_URL ?? 'http://localhost:4898').pathname;
  await app.open(formUrl);
  await expect(browser.locator('h1')).toContainText('Studio enquiry');
  await browser.locator('textarea, input[name="field0"]').fill('Please send a quiet homepage.');
  await browser.locator('button[type="submit"]').click();
  await expect(browser.locator('body')).toContainText('Your response was submitted.');

  await app.open('/editor/');
  const ui = workspacePage();
  if (await ui.locator('.shell').isVisible().catch(() => false)) {
    await screen.getByRole('button', 'Dashboard').tap();
  }
  await screen.getByRole('button', 'Forms').tap();
  await browser.locator('.site-forms-row:has-text("Studio enquiry") button:text-is("View submissions")').click();
  await expect(browser.locator('table')).toContainText('Please send a quiet homepage.');
});
