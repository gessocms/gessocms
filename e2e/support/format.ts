// Bold words and a link in plain text on a page, with the tools that come when words are selected.
import type { Browser, Page } from 'playwright-core';
import { drafts } from './releases.ts';
import { button } from './screens.ts';
import { call, withSite } from './parity.ts';

type Look = (page: Page, name: string) => Promise<unknown>;
type Node = { id: string; props: Record<string, unknown>; children: Node[] };

export function formatWords(browser: Browser, bin: string, look: Look = async () => {}, width = 1440) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    const { site: siteId } = await drafts(site);
    const home = pages.find((page) => !page.slug)!;
    const path = `/api/editor/pages/${home.id}`;
    const { root } = await call<{ root: { id: string } }>(editor, 'GET', path);
    const [text, heading] = ['01J00000000000000000000T0G', '01J00000000000000000000T0H'];
    const make = (id: string, kind: string, props: object, index: number) => ({ op: 'insert', parent: root.id, index, node: { id, kind, props, style: {}, children: [] } });
    await call(editor, 'POST', `/api/editor/sites/${siteId}/pages/${home.id}/changes`, {
      keep: true, patch: [make(heading, 'heading', { text: 'Fresh bread', level: 2 }, 0), make(text, 'text', { text: 'Bread & rolls every morning' }, 1)],
    });
    await editor.setViewportSize({ width, height: 900 });
    await editor.goto(`${base}/editor/?page=${home.id}`);
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    const block = (id: string) => canvas.locator(`[data-node-id="${id}"]`);
    const tools = canvas.getByRole('toolbar', { name: 'Selected words' });
    const word = async (id: string, offset: number) => {
      const at = await block(id).evaluate((el, n) => {
        const range = document.createRange();
        const walk = document.createTreeWalker(el, 4);
        const node = walk.nextNode()!;
        range.setStart(node, n);
        range.setEnd(node, n + 1);
        const [r, own] = [range.getBoundingClientRect(), el.getBoundingClientRect()];
        return { x: r.left - own.left + r.width / 2, y: r.top - own.top + r.height / 2 };
      }, offset);
      await block(id).dblclick({ position: at });
    };
    const saved = () => editor.locator('.save-state[data-state=saved]').waitFor({ state: 'attached' });
    const stored = async (id: string) => {
      const now = await call<{ root: Node }>(editor, 'GET', path);
      const { props } = now.root.children.find((one) => one.id === id)!;
      return { text: props.text, rich: !!props.rich };
    };

    await word(text, 9);
    await tools.waitFor();
    await look(editor, 'format-words');
    await tools.getByRole('button', { name: 'Bold' }).click();
    const pressed = await tools.getByRole('button', { name: 'Bold' }).getAttribute('aria-pressed');
    // The chooser that the writing editor has. Something of this site first.
    await tools.getByRole('button', { name: 'Link' }).click();
    const chooser = editor.getByRole('dialog', { name: /^Link to a page/ });
    await chooser.waitFor();
    await look(editor, 'format-chooser');
    await button(chooser, 'Type an address').click();
    const form = editor.getByRole('dialog', { name: 'Add a link' });
    await form.getByLabel('Link to').fill('example.org/rolls');
    await look(editor, 'format-address');
    await button(form, 'Add link').click();
    await form.waitFor({ state: 'detached' });
    await saved();
    await editor.waitForTimeout(600);
    const linked = await stored(text);

    // The same from the keyboard in a heading, which is bold already.
    await block(text).press('Escape');
    await tools.waitFor({ state: 'hidden' });
    await word(heading, 7);
    await tools.waitFor();
    const heads = await tools.getByRole('button').count();
    const bold = await tools.getByRole('button', { name: 'Bold' }).count();
    await editor.keyboard.press('ControlOrMeta+k');
    await editor.getByRole('dialog', { name: /^Link to a page/ }).waitFor();
    await editor.getByRole('dialog').locator('.rt-found button').first().click();
    await saved();
    await editor.waitForTimeout(600);
    const { text: headed } = await stored(heading);
    return { pressed, linked, heads, bold, headed };
  });
}
