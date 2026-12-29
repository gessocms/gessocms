// Someone who may write but not design: words, plain blocks and ready-made sections, and a look that is refused without stopping the work.
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { addHere, button, join, type Editor } from './screens.ts';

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
      await addHere(writer);
      const sheet = writer.getByRole('dialog', { name: 'Add content' });
      await sheet.waitFor();
      const offered = await sheet.getByRole('group', { name: 'What can be added' }).locator('.quick-row').evaluateAll((all) => all.map((row) => row.querySelector('strong')!.textContent));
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

/** Every tool that the canvas offers somebody who may not design, tried on every block of a page and taken back. */
export function tryEveryTool(browser: Browser, bin: string, starter = 'local-business') {
  return withSite(browser, bin, starter, async (site) => {
    const { base, editor, pages } = site;
    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    const refused: string[] = [];
    const used: Record<string, number> = {};
    type Store = { select(id: string): void; undo(): void; getState(): { page: { root: Block } | null } };
    const inside = <T, A>(act: (store: Store, flush: () => Promise<unknown>, given: A) => T | Promise<T>, given: A) =>
      writer.evaluate(
        ([act, given]) => {
          const gesso = (globalThis as unknown as { __gesso: { store: Store; flushPersist(): Promise<unknown> } }).__gesso;
          return (new Function(`return ${act as string}`)() as (...args: unknown[]) => T)(gesso.store, () => gesso.flushPersist(), given);
        },
        [String(act), given] as const,
      );
    const save = () => inside((_, flush) => flush().then(() => '', (cause: Error) => cause.message), null);
    try {
      await button(writer, 'I’ve saved my key').click();
      for (const page of pages) {
        const before = JSON.stringify((await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${page.id}`)).root);
        await writer.goto(`${base}/editor/?page=${page.id}`);
        await writer.locator('.shell .quick-row').first().waitFor();
        const canvas = writer.frameLocator('.canvas-frame');
        const bar = canvas.locator('#hands .bar:not(.words)');
        const all = await inside((store) => {
          const below = (block: Block): string[] => block.children.flatMap((child) => [child.id, ...below(child)]);
          return below(store.getState().page!.root);
        }, null);
        for (const id of all) {
          await inside((store, _, id: string) => store.select(id), id);
          await writer.waitForTimeout(30);
          // What only says why it cannot be used changes nothing.
          const names = await bar.isVisible().then((shown) => (shown ? bar.locator('button:not([aria-disabled=true])').evaluateAll((all) => all.map((each) => each.getAttribute('aria-label')!)) : []));
          for (const name of names.filter((name) => /^(Move (up|down|left|right)|(Add another|Copy this) .+|Remove( this .+)?)$/.test(name))) {
            const now = await inside((store) => JSON.stringify(store.getState().page!.root), null);
            await bar.getByRole('button', { name, exact: true }).evaluate((tool: HTMLElement) => tool.click(), undefined, { timeout: 2000 });
            // The first tool of all is loaded now.
            await writer.waitForFunction((was) => JSON.stringify((globalThis as unknown as Editor).__gesso.store.getState().page!.root) !== was, now);
            used[name] = (used[name] ?? 0) + 1;
            const said = await save();
            if (said) refused.push(`${page.slug} ${id} ${name}: ${said}`);
            await inside((store, _, id: string) => (store.undo(), store.select(id)), id);
            await save();
            await writer.waitForTimeout(30);
          }
        }
        const after = JSON.stringify((await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${page.id}`)).root);
        if (after !== before) refused.push(`${page.slug} is not as it was`);
      }
      return { used, refused };
    } finally {
      await writer.context().close();
    }
  });
}

/**
 * A writer pastes every block of every page behind every kind of block of another page, and adds every block
 * and every section that is offered. What the server refuses, or what puts nothing on the page, is told.
 */
export function pasteAndAddEverything(browser: Browser, bin: string, starter = 'local-business') {
  return withSite(browser, bin, starter, async (site) => {
    const { base, editor, pages } = site;
    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    const refused: string[] = [];
    const done = { pasted: 0, declined: 0, blocks: 0, sections: 0 };
    type Host = { __gesso: { act(act: object): void; flushPersist(): Promise<unknown>; store: { getState(): { page: { root: Block } }; undo(): void; select(id: string): void } } };
    const root = () => writer.evaluate(() => JSON.stringify((globalThis as unknown as Host).__gesso.store.getState().page.root));
    const below = (block: Block): Block[] => block.children.flatMap((child) => [child, ...below(child)]);
    /** Save, say what was refused and go back. */
    const settle = async (name: string) => {
      const said = await writer.evaluate(() => (globalThis as unknown as Host).__gesso.flushPersist().then(() => '', (cause: Error) => cause.message));
      if (said) refused.push(`${name}: ${said}`);
      await writer.keyboard.press('Escape');
      await writer.evaluate(() => (globalThis as unknown as Host).__gesso.store.undo());
      await writer.evaluate(() => (globalThis as unknown as Host).__gesso.flushPersist().catch(() => {}));
    };
    try {
      await button(writer, 'I’ve saved my key').click();
      const trees = await Promise.all(pages.map(async ({ id, slug }) => ({ id, slug, root: (await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${id}`)).root })));
      const target = trees.find(({ slug }) => slug === 'contact') ?? trees.at(-1)!;
      await writer.goto(`${base}/editor/?page=${target.id}`);
      await writer.locator('.shell .quick-row').first().waitFor();
      const canvas = writer.frameLocator('.canvas-frame');
      // Its tools are loaded with the first use.
      await writer.waitForFunction(() => Boolean((globalThis as unknown as Host).__gesso.act));
      const start = await root();
      const near = [...new Map(below(target.root).map((block) => [block.kind, block.id])).values()];
      for (const { slug, root: from } of trees) {
        for (const block of below(from)) {
          const html = `<p data-gesso="${JSON.stringify(block).replaceAll('&', '&amp;').replaceAll('"', '&quot;')}"></p>`;
          for (const id of near) {
            const was = await root();
            await writer.evaluate(([html, id]) => (globalThis as unknown as Host).__gesso.act({ what: 'paste', html, id }), [html, id] as const);
            // The first one brings the tools along, which takes as long as it takes.
            for (let i = 0; i < 200 && !(done.pasted + done.declined) && (await root()) === was; i++) await writer.waitForTimeout(50);
            if ((await root()) === was) done.declined++;
            else done.pasted++, await settle(`${slug}: ${block.kind} pasted at ${id}`);
          }
        }
      }
      const rows = writer.locator('.insert-sheet .quick-row:not([aria-haspopup])');
      await addHere(writer);
      await rows.first().waitFor();
      const names = await rows.locator('strong').allInnerTexts();
      await writer.keyboard.press('Escape');
      for (const name of names) {
        // A picture is chosen from the library first.
        if (name === 'Picture') continue;
        const was = await root();
        await addHere(writer);
        await rows.filter({ has: writer.locator('strong', { hasText: new RegExp(`^${name}$`) }) }).click();
        if ((await root()) === was) refused.push(`${name} is not on the page`);
        done.blocks++;
        await settle(name);
      }
      await writer.locator('.insert-sheet').waitFor({ state: 'detached' });
      const open = button(writer, 'Add a section');
      const shown = writer.locator('.section-chooser li button');
      await open.click();
      // This site has no posts to show, which the server says a moment later.
      await writer.locator('.section-chooser li button:disabled', { hasText: 'Latest posts' }).waitFor();
      const sections = await shown.evaluateAll((all) => all.flatMap((each, at) => ((each as HTMLButtonElement).disabled ? [] : [at])));
      await writer.keyboard.press('Escape');
      for (const at of sections) {
        const was = await root();
        await open.click();
        const name = (await shown.nth(at).innerText()).split('\n')[0];
        await shown.nth(at).click();
        if ((await root()) === was) refused.push(`${name} is not on the page`);
        done.sections++;
        await settle(name);
      }
      if ((await root()) !== start) refused.push('the page is not as it was');
      await canvas.locator('#page').waitFor();
      return { done, refused };
    } finally {
      await writer.context().close();
    }
  });
}
