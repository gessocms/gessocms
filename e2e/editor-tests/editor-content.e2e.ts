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

test('new collection form closes on success and names a duplicate slug', async ({ app, screen }) => {
  await app.open('/#content');
  await expect(screen.getByRole('button', 'Posts')).toBeVisible();

  await screen.getByRole('button', 'New collection').tap();
  await screen.getByLabel('Collection name').fill('Notes');
  await screen.getByRole('button', 'Create').tap();
  await expect(screen.getByRole('button', 'Notes')).toBeVisible();
  await expect(screen.getByLabel('Collection name')).not.toBeVisible();

  await screen.getByRole('button', 'New collection').tap();
  await screen.getByLabel('Collection name').fill('Posts');
  await screen.getByRole('button', 'Create').tap();
  await expect(screen.getByRole('alert')).toContainText('A collection with this slug already exists.');
});

test('add, edit and remove a collection field', async ({ app, screen }) => {
  await app.open('/#content');
  await expect(screen.getByRole('button', 'Posts')).toBeVisible();
  await expect(screen.getByRole('button', 'Remove Title')).not.toBeVisible();

  await screen.getByRole('button', 'New field').tap();
  await screen.getByRole('textbox', 'Name').fill('Summary');
  await screen.getByRole('textbox', 'Key').fill('summary');
  await screen.getByRole('button', 'Add field').tap();
  await expect(screen.getByRole('button', 'Edit Summary')).toBeVisible();

  await screen.getByRole('button', 'Edit Summary').tap();
  await screen.getByRole('textbox', 'Name').fill('Excerpt');
  await screen.getByRole('button', 'Save field').tap();
  await expect(screen.getByRole('button', 'Edit Excerpt')).toBeVisible();

  await screen.getByRole('button', 'Remove Excerpt').tap();
  await expect(screen.getByText('Removes this field and deletes its value from every item.')).toBeVisible();
  await screen.getByRole('button', 'Confirm remove Excerpt').tap();
  await expect(screen.getByRole('button', 'Edit Excerpt')).not.toBeVisible();
});

test('asks for a new required field when the item is published', async ({ app, browser, screen }) => {
  await app.open('/#content');
  await expect(screen.getByRole('button', 'Posts')).toBeVisible();

  await screen.getByRole('button', 'New item').tap();
  await screen.getByRole('textbox', 'Title').fill('Required probe');
  await screen.getByRole('textbox', 'Slug').fill('required-probe');
  await screen.getByRole('button', 'Create').tap();
  await expect(screen.getByRole('row', 'Required probe')).toBeVisible();

  await screen.getByRole('button', 'New field').tap();
  await screen.getByRole('textbox', 'Name').fill('Subtitle');
  await screen.getByLabel('Required').tap();
  await screen.getByRole('button', 'Add field').tap();
  await expect(screen.getByRole('button', 'Edit Subtitle')).toBeVisible();

  await screen.getByRole('button', 'Open Required probe').tap();
  await browser.locator('.content-panel select').selectOption('published');
  await screen.getByRole('button', 'Save').tap();
  await expect(screen.getByRole('alert')).toContainText('required');
});
