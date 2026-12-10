// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
//
// Named versions / restore need the #2 repositories and the persistence follow-up.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('edit, undo and redo restore the heading text', async ({ app, screen }) => {
  await app.open('/');
  const text = screen.getByRole('textbox', 'Text');
  await expect(text).toHaveValue('Make something quiet.');

  await text.fill('Hello');
  await expect(text).toHaveValue('Hello');

  await screen.getByRole('button', 'Undo').tap();
  await expect(text).toHaveValue('Make something quiet.');

  await screen.getByRole('button', 'Redo').tap();
  await expect(text).toHaveValue('Hello');

  await text.press('Control+z');
  await expect(text).toHaveValue('Make something quiet.');
  await text.press('Control+Shift+z');
  await expect(text).toHaveValue('Hello');
});
