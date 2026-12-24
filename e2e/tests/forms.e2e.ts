// Create a hosted form, submit it anonymously, then read the reply in the workspace.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, openScreen, workspacePage } from '../support/workspace.ts';

test('submit a hosted form and see the response in the workspace', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Forms Tester');
  await openScreen('Forms');
  await expect(browser.locator('h1:text-is("Messages")')).toBeVisible();
  await screen.getByRole('button', 'New form').tap();
  await screen.getByLabel('Form name').fill('Studio enquiry');
  await screen.getByLabel('Question').fill('Message');
  await screen.getByRole('button', 'Create form').tap();
  await expect(browser.locator('main :text("Studio enquiry")').first()).toBeVisible();

  await browser.locator('.site-forms-row:has-text("Studio enquiry") button[aria-haspopup]').click();
  const href = await browser
    .locator('.site-forms-row:has-text("Studio enquiry") .menu a:text-is("Open form")')
    .getAttribute('href');
  expect(href).toMatch(/\/forms\//);
  const formUrl = new URL(href ?? '', process.env.APP_URL ?? 'http://localhost:4898').pathname;
  await app.open(formUrl);
  await expect(browser.locator('h1')).toContainText('Studio enquiry');
  // The hidden spam trap may not make the page wider, in either direction of reading.
  const wider = await workspacePage().locator('html').evaluate((html) => ['ltr', 'rtl'].map((dir) => {
    html.dir = dir;
    return html.scrollWidth - html.clientWidth;
  }));
  expect(wider).toEqual([0, 0]);
  await browser.locator('textarea, input[name="field0"]').fill('Please send a quiet homepage.');
  await browser.locator('button[type="submit"]').click();
  await expect(browser.locator('body')).toContainText('Your answers have been sent.');

  await app.open('/editor/');
  const ui = workspacePage();
  if (await ui.locator('.shell').isVisible().catch(() => false)) {
    await screen.getByRole('button', 'Back to Home').tap();
  }
  await browser.locator('.site-nav a:has-text("Messages")').click();
  // The newest message stands first, marked as new, and opens where it stands.
  const row = browser.locator('.message.is-new').first();
  await expect(row).toContainText('Please send a quiet homepage.');
  await expect(browser.locator('.site-nav .nav-count')).toContainText('1');
  await browser.locator('.message.is-new .message-open').first().click();
  await expect(browser.locator('.message-body')).toContainText('Please send a quiet homepage.');
  await browser.locator('.message.is-new').waitFor({ state: 'detached' });
  await browser.locator('.site-forms-row:has-text("Studio enquiry") a:text-is("Read messages")').click();
  await expect(browser.locator('h1:text-is("Studio enquiry")')).toBeVisible();
  await expect(browser.locator('.message')).toContainText('Please send a quiet homepage.');
});
