// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('inline text edit, add a block, undo, and Ctrl+Y redo', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  const heading = frame.getByRole('heading', 'Make something quiet.');
  await expect(heading).toBeVisible();
  await expect(screen.getByRole('combobox', 'Add block')).toBeVisible();

  await heading.dblclick();
  await heading.fill('A quieter heading');
  await frame.locator('[contenteditable]').press('Enter');
  await expect(screen.getByRole('treeitem', 'heading · A quieter heading')).toBeVisible();

  await screen.getByRole('button', 'Undo').tap();
  await expect(screen.getByRole('treeitem', 'heading · Make something quiet.')).toBeVisible();

  await screen.getByRole('treeitem', 'heading · Make something quiet.').press('Control+y');
  await expect(screen.getByRole('treeitem', 'heading · A quieter heading')).toBeVisible();

  await expect(screen.getByRole('combobox', 'Add block')).toBeVisible();
  await browser.locator('select[aria-label="Add block"]').selectOption({ label: 'Paragraph' });
  await expect(screen.getByRole('treeitem', 'text · Paragraph')).toBeVisible();
  await screen.getByRole('button', 'Remove block').tap();
  await expect(screen.getByRole('treeitem', 'text · Paragraph')).not.toBeVisible();
});
