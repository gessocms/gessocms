// A suggestion about how a page looks: dark mode, a table, what is in a tab, a look of a shared part and the
// design of the site. A person reads all of it, keeps it, and it can be taken back after somebody else wrote.
import type { Browser, Page } from 'playwright-core';
import { ask } from './connect.ts';
import { call, withSite } from './parity.ts';
import { id, watched } from './suggestion.ts';

type Block = { id: string; kind: string; props: Record<string, unknown>; style: Record<string, string>; children: Block[] };
const block = (kind: string, props: Record<string, unknown> = {}, children: Block[] = [], style: Record<string, string> = {}): Block => ({ id: id(), kind, props, style, children });
const text = (words: string, style?: Record<string, string>) => block('text', { text: words }, [], style);

export function reviewALook(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}, language = 'en') {
  return withSite(browser, bin, 'product-launch', async ({ base, editor, pages }) => {
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const site = `/api/editor/sites/${sites[0].id}`;
    const home = pages.find((page) => !page.slug)!;
    const write = (page: string, patch: unknown[]) => call(editor, 'POST', `${site}/pages/${page}/changes`, { keep: true, patch });
    const design = await call<{ revision: number; own: object }>(editor, 'GET', `${site}/design`);
    await call(editor, 'PUT', `${site}/design`, { revision: design.revision, own: { ...design.own, dark: 'choice' } });

    // A shared part with a second look, and a page with a table and tabs.
    const title = block('heading', { text: 'Call us', level: 2 });
    const part = await call<{ id: string; root: Block }>(editor, 'POST', `${site}/parts`, { name: 'Call', node: block('section', {}, [title]) });
    const inside = part.root.children[0].children[0].id;
    await write(part.id, [
      { op: 'set', id: part.root.id, prop: 'variants', value: [{ id: 'night', name: 'Night' }] },
      { op: 'set', id: inside, prop: 'shared', value: { name: 'Title', looks: { night: { style: { color: '#7a1f3d' } } } } },
    ]);
    const table = block('table', { text: 'Prices', head: true, repeats: 'row' }, [['Size', 'Price'], ['Small', '€4']].map((row) => block('container', {}, row.map((cell) => text(cell)))));
    const tabs = block('tabs', { repeats: 'tab' }, [['Morning', 'We open at eight.'], ['Evening', 'We close at six.']].map(([name, words]) => block('accordion', { text: name }, [text(words)])));
    const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`);
    const shared = block('part', { part: part.id });
    const all = block('section', {}, [text('Baked this morning', { color: '#333333' }), table, tabs]);
    await write(home.id, [shared, all].map((node) => ({ op: 'insert', parent: root.id, index: 0, node })));

    // The app reads the page as it writes it: by the names of its lines.
    const { key } = await call<{ key: string }>(editor, 'POST', '/api/editor/connect/keys', { name: 'Claude', level: 'suggest', days: 30 });
    const tool = async (name: string, args: Record<string, unknown>) => {
      const { body } = await ask(base, key, { method: 'tools/call', params: { name, arguments: args } });
      const said = body.result.content[0].text as string;
      if (body.result.isError) throw new Error(`${name}: ${said}`);
      return said;
    };
    const read = await tool('read_content', { at: '/' });
    const at = (words: string) => `/#${/\[(\w+)\]/.exec(read.split('\n').find((line) => line.includes(words)) ?? '')![1]}`;
    const edited = await tool('edit_content', {
      note: 'Warmer in the evening', edits: [
        { at: at('Baked this morning'), do: 'set', name: 'style.dark:color', value: '#ffd9a0' },
        { at: at('€4'), do: 'set', value: '€5' },
        { at: at('We close at six.'), do: 'set', value: 'We close at seven.' },
        { at: at('variants: night'), do: 'set', name: 'variant', value: 'Night' },
      ],
    });
    const change = /ch_\w+/.exec(edited)![0];
    await tool('edit_site', { note: 'Warmer in the evening', change, design: { 'color.accent': '#7a3d0c', 'dark.accent': '#7fd6b4' } });

    const outside = await watched(editor);
    await editor.context().addCookies([{ name: 'gesso_language', value: language, url: `${base}/editor/` }]);
    await editor.setViewportSize({ width: 1440, height: 1000 });
    await editor.goto(`${base}/editor/?change=${change}`);
    await editor.locator('.review ins').first().waitFor();
    const says = await editor.locator('.review').innerText();
    const page = editor.getByRole('article').filter({ hasText: '€5' }).first();
    const press = (name: string) => page.getByRole('button', { name, exact: true });
    const words = { en: ['Show it on the page', 'Dark', 'With the suggestion'], 'pt-BR': ['Mostrar na página', 'Escuro', 'Com a sugestão'], es: ['Mostrarlo en la página', 'Oscuro', 'Con la sugerencia'] }[language]!;
    await press(words[0]).click();
    const drawn = page.locator('.side-page iframe').last().contentFrame();
    const color = (what: string) => drawn.getByText(what).last().evaluate((el) => getComputedStyle(el).color);
    await drawn.getByText('Baked this morning').waitFor();
    // The change is in the second tab, and no click is needed to read it.
    const was = page.locator('.side-page iframe').first().contentFrame();
    const open = [await was.getByText(/We close at/).last().isVisible(), await drawn.getByText(/We close at/).last().isVisible()];
    const light = await color('Baked this morning');
    await look(editor, 'light');
    await press(words[1]).click();
    await editor.waitForTimeout(300);
    const dark = await drawn.getByText('Baked this morning').last().evaluate((el) => new Promise<string>((done) => {
      const see = (left: number) => (getComputedStyle(el).color === 'rgb(255, 217, 160)' || !left ? done(getComputedStyle(el).color) : void setTimeout(see, 50, left - 1));
      see(60);
    }));
    await look(editor, 'dark');
    await editor.setViewportSize({ width: 390, height: 844 });
    await editor.waitForTimeout(300);
    const wide = await editor.evaluate(() => document.documentElement.scrollWidth);
    await page.locator('.side-page').last().evaluate((el) => el.scrollIntoView({ block: 'center' }));
    await drawn.getByText('Baked this morning').last().waitFor();
    await look(editor, 'phone');
    await editor.setViewportSize({ width: 1440, height: 1000 });

    // Kept, then a person writes elsewhere on the page. Taking it back leaves that alone.
    const seen = (await call<{ seen: string }>(editor, 'GET', `${site}/changes/${change}`)).seen;
    await call(editor, 'POST', `${site}/changes/${change}/keep`, { seen });
    const small = all.children[1].children[1].children[0].id;
    await write(home.id, [{ op: 'set', id: small, prop: 'text', value: 'Tiny' }]);
    await editor.reload();
    await editor.locator('.review-over').waitFor();
    await look(editor, 'kept');
    await call(editor, 'POST', `${site}/changes/${change}/undo`, {});
    const after = JSON.stringify((await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`)).root);
    const accent = JSON.stringify((await call<{ own: object }>(editor, 'GET', `${site}/design`)).own);
    return {
      says, open, light, dark, wide, away: outside,
      left: { theirs: after.includes('Tiny'), price: after.includes('€4') && !after.includes('€5'), dark: after.includes('dark:color'), look: after.includes('"variant"'), design: accent.includes('#7fd6b4') },
    };
  });
}
