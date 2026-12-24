// A number and words are found wherever they stand, and the search leads to the place that has them.
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';

type Shot = (page: Page, name: string) => Promise<unknown>;

export function findTexts(browser: Browser, bin: string, shot: Shot = async () => {}) {
  return withSite(browser, bin, 'blog', async ({ base, editor, pages }) => {
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const write = (title: string, body: string) => call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title, body } });
    await write('Where we are', '<p>Call <strong>(555)</strong> 0100 before noon.</p>');
    await write('Winter', '<p>Our Crème brûlée is back. <a href="tel:+15550100">Order one</a></p>');
    await write('東京店', '<p>本日の営業時間は九時から</p>');
    const about = pages.find((page) => page.slug === 'about')!;
    const { root } = await call<{ root: { id: string } }>(editor, 'GET', `/api/editor/pages/${about.id}`);
    const block = '01J00000000000000000000CA1';
    const node = { id: block, kind: 'text', props: { text: 'Ring 555-01-00' }, style: {}, children: [] };
    await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/pages/${about.id}/changes`, { keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node }] });

    const palette = editor.getByRole('dialog', { name: 'Search and commands' });
    const input = palette.getByRole('combobox');
    const options = palette.getByRole('option');
    const search = async (text: string) => {
      if (!(await palette.isVisible())) {
        await editor.goto(`${base}/editor/`);
        await editor.locator('.page-search').click();
      }
      const answer = editor.waitForResponse((r) => new URL(r.url()).searchParams.get('q') === text);
      await input.fill(text);
      await answer;
      await palette.locator('li mark, [role=status]:has-text("Nothing")').first().waitFor();
      return palette.locator('li:has(mark)').evaluateAll((all) => all.map((li) => `${li.querySelector('span')!.textContent}: ${li.querySelector('mark')!.textContent}`).sort());
    };
    const number = await search('5550100');
    await shot(editor, 'number');
    const words = await search('creme bru');
    const japanese = await search('営業時間');
    const nothing = await search('zeppelin');
    const said = await palette.locator('[role=status]').textContent();
    await shot(editor, 'nothing');

    // With the keyboard to the field of the post.
    await search('before noon');
    await editor.keyboard.press('Enter');
    const body = editor.getByRole('textbox', { name: 'Text', exact: true });
    await body.waitFor();
    await editor.waitForFunction(() => !!document.activeElement?.closest('[data-field=body]'));
    const address = [...new URL(editor.url()).searchParams.keys()];
    await shot(editor, 'field');

    // A file opens in Media, where its description and its uses are.
    const file = await editor.evaluate(async () => {
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 40;
      const form = new FormData();
      form.set('file', await new Promise<Blob>((done) => canvas.toBlob((blob) => done(blob!))), 'ferry.png');
      form.set('alt', 'The Lisbon ferry');
      const csrf = /gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
      return ((await (await fetch('/api/editor/media', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form })).json()) as { id: string }).id;
    });
    await search('lisbon ferry');
    await editor.keyboard.press('Enter');
    await editor.getByLabel('Describe the picture of ferry.png').waitFor();
    const media = new URL(editor.url()).search === `?tab=Media&file=${file}`;
    await shot(editor, 'file');

    // And to the block of the page.
    await search('555-01-00');
    await options.filter({ hasText: 'Ring' }).click();
    await editor.waitForFunction((id) => globalThis.__gesso?.store.getState().selection === id, block);
    const left = new URL(editor.url()).search;
    await shot(editor, 'block');
    return { number, words, japanese, nothing, said, address, media, block: left === `?page=${about.id}` };
  });
}

declare global {
  var __gesso: { store: { getState: () => { selection?: string | null } } } | undefined;
}
