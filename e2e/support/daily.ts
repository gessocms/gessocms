// What a person who writes every day relies on: a link found by its words, a page without empty sections, and a note for the reviewer.
import type { Browser } from 'playwright-core';
import { call, publishAndVisit, withSite } from './parity.ts';
import { button, join } from './screens.ts';

type Item = { id: string; data: { body?: string } };
type State = { status: string; note: string };

export function writeDaily(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, visitor, pages } = site;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const write = (title: string) => call<Item>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title, body: '<p>Read this</p>' } });

    // The tags are all drafts, so visitors do not see the section about them.
    await publishAndVisit(site, pages.find((page) => !page.slug)!);
    const empty = await visitor.getByText('Browse by tag').count();

    const linked = await write('With a link');
    await editor.goto(`${base}/editor/?item=${linked.id}`);
    const body = editor.getByRole('textbox', { name: 'Text', exact: true });
    await body.click();
    await editor.keyboard.press('ControlOrMeta+a');
    await editor.keyboard.press('ControlOrMeta+k');
    await editor.locator('.rt-form').waitFor();
    await editor.keyboard.type('about');
    await editor.keyboard.press('Enter');
    const words = await editor.locator('.rt-picker input[type=search]').inputValue();
    await editor.locator('.rt-picker').getByText('/about', { exact: true }).waitFor();
    const kept = editor.waitForResponse((r) => r.request().method() === 'PATCH' && new URL(r.url()).pathname.endsWith(linked.id));
    await editor.keyboard.press('Enter');
    await kept;
    const { data } = await call<Item>(editor, 'GET', `/api/editor/items/${linked.id}`);

    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    try {
      await button(writer, 'I’ve saved my key').click();
      const state = (id: string) => call<State>(writer, 'GET', `/api/editor/items/${id}/approval`).then(({ status, note }) => [status, note]);
      const plain = await write('Without a note');
      await writer.goto(`${base}/editor/?item=${plain.id}`);
      await button(writer, 'Send for review').click();
      await writer.locator('.notice').getByText('is sent for review.').waitFor();

      const noted = await write('With a note');
      await writer.goto(`${base}/editor/?item=${noted.id}`);
      await button(writer, 'More ways to send').focus();
      await writer.keyboard.press('Enter');
      await button(writer, 'Send with a note or to somebody…').focus();
      await writer.keyboard.press('Enter');
      await writer.getByRole('dialog', { name: 'Send this post for review' }).waitFor();
      await writer.keyboard.type('Is the date right?');
      await writer.keyboard.press('Tab');
      await writer.keyboard.press('Tab');
      await writer.keyboard.press('Enter');
      await writer.locator('.notice').getByText('with your note').waitFor();
      return { empty, words, body: data.body, plain: await state(plain.id), noted: await state(noted.id) };
    } finally {
      await writer.context().close();
    }
  });
}
