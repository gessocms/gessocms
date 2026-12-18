// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('tabs switch and the selection survives a reload via the URL hash', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const design = screen.getByRole('tab', 'Design');
  const content = screen.getByRole('tab', 'Content');
  const ai = screen.getByRole('tab', 'AI');

  await expect(design).toHaveAttribute('aria-selected', 'true');
  await content.tap();
  await expect(content).toHaveAttribute('aria-selected', 'true');
  await expect(design).toHaveAttribute('aria-selected', 'false');
  await ai.tap();
  await expect(ai).toHaveAttribute('aria-selected', 'true');
  await expect(content).toHaveAttribute('aria-selected', 'false');

  await browser.reload();
  await expect(screen.getByRole('tab', 'AI')).toHaveAttribute('aria-selected', 'true');
  await screen.getByRole('button', 'Menu').tap();
  await expect(screen.getByRole('button', 'Sign out')).toBeVisible();
});
