// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace } from '../support/workspace.ts';

test('inline heading edit persists through undo', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Inline Tester');

  await screen.getByRole('button', 'New page').tap();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Page title').fill('Inline');
  await screen.getByLabel('Page address').fill('inline-qa');
  await screen.getByRole('button', 'Create').tap();
  await expect(dialog).toBeHidden();

  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  const heading = frame.getByRole('heading', 'Inline');
  await expect(heading).toBeVisible();
  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', 'Hide panels').tap();
  await expect(browser.locator('.layers')).toBeHidden();
  await heading.tap();
  await heading.fill('Edited inline');
  await frame.locator('[contenteditable]').press('Enter');
  await expect(frame.getByRole('heading', 'Edited inline')).toBeVisible();

  await screen.getByRole('button', 'Show the panels').tap();
  await expect(browser.locator('.layers')).toBeVisible();
  await screen.getByRole('button', 'Undo').tap();
  await expect(screen.getByRole('button', 'Build')).toBeVisible();
  await expect(frame.getByRole('heading', 'Inline')).toBeVisible();
});
