// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, uniqueSlug, workspacePage } from '../support/workspace.ts';

test('write an article with the keyboard, add a picture, save it and find it again', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Writing Tester');
  const page = workspacePage();
  const slug = uniqueSlug('article');

  await page.getByRole('button', { name: 'Collections', exact: true }).click();
  await page.getByRole('button', { name: 'New collection', exact: true }).click();
  await page.getByLabel('Collection name').fill(slug);
  await page.getByRole('button', { name: 'Create', exact: true }).click();
  await page.getByRole('button', { name: 'New field', exact: true }).click();
  await page.getByLabel('Name', { exact: true }).fill('Body');
  await page.getByLabel('Type').selectOption('richtext');
  await page.getByRole('button', { name: 'Add field', exact: true }).click();
  await page.getByRole('button', { name: 'Edit Body' }).waitFor();
  await page.getByRole('button', { name: 'New item', exact: true }).click();
  await page.getByLabel('Title', { exact: true }).fill(slug);

  const text = page.getByRole('textbox', { name: 'Body' });
  await text.click();
  await page.keyboard.type('## The harbor\nIt is **quiet** here.\n[] Bring rope\nand a flask\n\n/table');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Day');
  await page.keyboard.press('Tab');
  await page.keyboard.type('Tide');
  await text.getByRole('heading', { name: 'The harbor' }).waitFor();
  await text.getByRole('checkbox').first().check();

  // A picture goes to the library, and saving waits for it.
  await text.getByText('here.').click();
  await page.keyboard.press('End');
  const [chooser] = await Promise.all([
    page.waitForEvent('filechooser'),
    page.keyboard.type('\n/upload').then(() => page.keyboard.press('Enter')),
  ]);
  await chooser.setFiles({
    name: 'dot.png',
    mimeType: 'image/png',
    buffer: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64'),
  });
  await text.locator('img[src^="/media/"]').waitFor();

  await page.getByRole('button', { name: 'Write in full screen' }).click();
  await page.getByRole('dialog', { name: 'Writing: Body' }).waitFor();
  await page.getByRole('button', { name: 'Done', exact: true }).click();

  const answer = page.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/items'));
  await page.getByRole('button', { name: 'Create', exact: true }).click();
  const saved = ((await (await answer).json()) as { data: { body: string } }).data.body;
  expect(saved).toContain('<h2>The harbor</h2><p>It is <strong>quiet</strong> here.</p><figure><img src="/media/');
  expect(saved).toContain('<ul><li data-checked="true">Bring rope</li><li data-checked="false">and a flask</li></ul>');
  expect(saved).toContain('<table><thead><tr><th>Day</th><th>Tide</th><th></th></tr></thead>');

  await page.reload();
  await page.getByRole('button', { name: 'Collections', exact: true }).click();
  await page.getByRole('button', { name: slug, exact: true }).click();
  await page.getByRole('button', { name: `Open ${slug}` }).click();
  await text.getByRole('heading', { name: 'The harbor' }).waitFor();
  expect(await text.getByRole('checkbox').first().isChecked()).toBe(true);
});
