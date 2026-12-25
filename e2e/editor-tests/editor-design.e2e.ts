// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { showOn } from '../support/device.ts';

test('select a heading, change font size and padding, canvas updates', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  const heading = frame.getByRole('heading', 'Make something quiet.');
  await expect(heading).toBeVisible();
  await heading.tap();

  const size = screen.getByRole('textbox', 'Font size');
  await size.fill('32');
  await expect(size).toHaveValue('32');

  // Words show the five settings they need most, and the others under this.
  await screen.getByRole('button', /^All settings/).tap();
  await browser.locator('.d-more summary').filter({ hasText: 'Spacing' }).tap();
  const padding = screen.getByRole('textbox', 'Padding');
  await padding.fill('24');
  await expect(padding).toHaveValue('24');

  await expect
    .poll(() => heading.getAttribute('style'))
    .toMatch(/font-size:\s*32px/);
  await expect
    .poll(() => heading.getAttribute('style'))
    .toMatch(/padding:\s*24px/);

  await expect(screen.getByRole('combobox', 'Text color')).toBeVisible();
});

test('a phone style changes phones only, says so, and can be reset', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const heading = browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.');
  await expect(heading).toBeVisible();
  await heading.tap();
  const size = screen.getByRole('textbox', 'Font size');
  const style = () => heading.getAttribute('style');
  await size.fill('48');
  await expect.poll(style).toMatch(/font-size:\s*48px/);

  await showOn(screen, 'Phone (390px)');
  await expect(size).toHaveValue('48');
  await size.fill('28');
  await expect.poll(style).toMatch(/font-size:\s*28px/);
  await expect(browser.locator('.d-at')).toContainText('phones, 480 px and narrower');

  await showOn(screen, 'Desktop (1280px)');
  await expect.poll(style).toMatch(/font-size:\s*48px/);
  await expect(size).toHaveValue('48');
  await expect(browser.locator('.d-cell small').first()).toHaveText('Set separately for phone');

  await showOn(screen, 'Phone (390px)');
  await screen.getByRole('button', 'Reset Font size').tap();
  await expect(size).toHaveValue('48');
  await expect.poll(style).toMatch(/font-size:\s*48px/);
});
