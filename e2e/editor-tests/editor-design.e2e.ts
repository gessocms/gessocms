// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('select a heading, change font size and padding, canvas updates', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  const heading = frame.getByRole('heading', 'Make something quiet.');
  await expect(heading).toBeVisible();
  await heading.tap();

  const size = screen.getByRole('textbox', 'Font size');
  await size.fill('32');
  await expect(size).toHaveValue('32');

  const padding = screen.getByRole('textbox', 'Padding');
  await padding.fill('24');
  await expect(padding).toHaveValue('24');

  await expect
    .poll(() => heading.getAttribute('style'))
    .toMatch(/font-size:\s*32px/);
  await expect
    .poll(() => heading.getAttribute('style'))
    .toMatch(/padding:\s*24px/);

  await expect(screen.getByRole('textbox', 'Text color')).toBeVisible();
});
