// Someone who may write but not design: words, plain blocks and ready-made sections, and a look that is refused without stopping the work.
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button, join, type Editor } from './screens.ts';

type Block = { id: string; kind: string; props: { text?: string }; style: Record<string, string>; children: Block[] };
type Shot = (page: Page, name: string) => Promise<unknown>;

export function writeWithoutDesign(browser: Browser, bin: string, shot: Shot = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    const about = pages.find((page) => page.slug === 'about')!;
    const stored = () => call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${about.id}`).then(({ root }) => JSON.stringify(root));
    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    try {
      await button(writer, 'I’ve saved my key').click();
      await writer.goto(`${base}/editor/?page=${about.id}`);
      const list = writer.locator('.quick');
      await list.waitFor();

      // Only plain blocks and sections that Gesso knows are offered.
      await button(list, '+ Add').click();
      const sheet = list.getByRole('dialog', { name: 'Add content' });
      const offered = await sheet.locator('p ~ .quick-row').evaluateAll((all) => all.map((row) => row.querySelector('strong')!.textContent));
      await shot(writer, 'add');
      await sheet.getByRole('button', { name: /^Text/ }).first().click();
      const text = list.locator('.quick-item:has([aria-expanded=true]) textarea').first();
      await text.waitFor();
      await text.fill('We moved to a new shop.');
      await writer.evaluate(() => (globalThis as unknown as Editor).__gesso.flushPersist());
      const added = (await stored()).includes('We moved to a new shop.');
      await shot(writer, 'text');
      // What this person added is theirs to take away.
      const mine = await button(list, 'Remove').count();

      // A look, as an extension or an old tab could send it.
      const refused = await writer.evaluate(async () => {
        const { store, flushPersist } = (globalThis as unknown as Editor & { __gesso: { store: { apply(ops: unknown[]): void } } }).__gesso;
        const { page } = store.getState();
        store.apply([{ op: 'set_style', id: page!.root.children[0].id, prop: 'color', value: '#ff0000' }]);
        return flushPersist().then(() => 'saved', (cause: Error) => cause.message);
      });
      await writer.getByText('Only people who may change the design').first().waitFor();
      await shot(writer, 'refused');
      const kept = writer.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/changes') && r.ok());
      await text.fill('We moved to a bigger shop.');
      await kept;
      const after = await stored();
      return { offered, added, mine, refused, goesOn: after.includes('a bigger shop'), kept: !after.includes('#ff0000') };
    } finally {
      await writer.context().close();
    }
  });
}
