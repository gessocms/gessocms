// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('create a collection item, edit it, see it in the rows', async ({ app, screen }) => {
  await app.open('/#content');
  await expect(screen.getByRole('button', 'Posts')).toBeVisible();

  await screen.getByRole('button', 'New item').tap();
  await expect(screen.getByRole('heading', 'New item')).toBeVisible();
  await screen.getByRole('textbox', 'Title').fill('Hello');
  await screen.getByRole('textbox', 'Slug').fill('hello');
  await screen.getByRole('button', 'Create').tap();

  await expect(screen.getByRole('row', 'Hello')).toBeVisible();
  await screen.getByRole('button', 'Open Hello').tap();
  await expect(screen.getByRole('heading', 'Edit item')).toBeVisible();
  await screen.getByRole('textbox', 'Title').fill('Hello world');
  await screen.getByRole('button', 'Save').tap();
  await expect(screen.getByRole('row', 'Hello world')).toBeVisible();
});
