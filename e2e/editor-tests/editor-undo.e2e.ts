// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
//
// Named versions / restore need the #2 repositories and the persistence follow-up.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('edit, undo and redo restore the heading font size', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  await frame.getByRole('heading', 'Make something quiet.').tap();

  const size = screen.getByRole('textbox', 'Font size');
  await expect(size).toHaveValue('');

  await size.fill('32');
  await expect(size).toHaveValue('32');

  await screen.getByRole('button', 'Undo').tap();
  await expect(size).toHaveValue('');

  await screen.getByRole('button', 'Redo').tap();
  await expect(size).toHaveValue('32');

  await size.press('Control+z');
  await expect(size).toHaveValue('');
  await size.press('Control+Shift+z');
  await expect(size).toHaveValue('32');
  await size.press('Control+z');
  await expect(size).toHaveValue('');
  await expect(screen.getByRole('combobox', 'Add block')).toBeVisible();
  await size.press('Control+y');
  await expect(size).toHaveValue('32');
});
