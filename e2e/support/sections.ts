// What a shop owner does with a new site: a section from the pictures, a map, a form, and the facts of the starter.
import type { Browser, Page } from 'playwright-core';
import { call, publishAndVisit, withSite } from './parity.ts';
import { button, type Editor } from './screens.ts';

type Saved = { root: { kind: string; props: Record<string, unknown>; children: Saved['root'][] } };
type Finding = { code: string; message: string };

/** Find a ready-made section by a word and add it. */
export async function addSection(editor: Page, name: string, word = name): Promise<void> {
  await button(editor, 'Add a section').click();
  const dialog = editor.getByRole('dialog', { name: 'Add a section' });
  await dialog.getByLabel('Search sections').fill(word);
  await button(dialog, name).click();
  await dialog.waitFor({ state: 'detached' });
}

const kinds = ({ kind, children }: Saved['root']): string[] => [kind, ...children.flatMap(kinds)];

export function openShop(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    const contact = pages.find((page) => page.slug === 'contact')!;
    const open = async () => {
      await editor.goto(`${base}/editor/?page=${contact.id}`);
      await editor.waitForFunction(() => !!(globalThis as unknown as Editor).__gesso?.store.getState().page);
    };
    const kept = () => editor.evaluate(() => (globalThis as unknown as Editor).__gesso.flushPersist());
    const samples = async () => {
      const { findings } = await call<{ findings: Finding[] }>(editor, 'GET', `/api/editor/pages/${contact.id}/checks`);
      return findings.filter((f) => f.code === 'sample_fact').map((f) => f.message);
    };

    // In Edit mode, by a word that is not in its name.
    await open();
    const before = await samples();
    await button(editor, 'Edit').click();
    await addSection(editor, 'Questions', 'faq');
    await kept();
    await button(editor, 'Build').click();
    await editor.getByRole('combobox', { name: 'Add block' }).selectOption({ label: 'Map' });
    await editor.getByLabel('Place').fill('Gartenstraße 12, Köln');
    await editor.getByLabel('Place').press('Tab');
    await kept();
    const { root } = await call<Saved>(editor, 'GET', `/api/editor/pages/${contact.id}`);

    await publishAndVisit(site, contact);
    const map = await visitor.locator('iframe').last().getAttribute('src');
    // Folded out with the keyboard, without a script.
    const question = visitor.locator('summary').first();
    await question.focus();
    await visitor.keyboard.press('Enter');
    const answer = await visitor.locator('details').first().locator('p').isVisible();
    const scripts = await visitor.locator('script').count();
    // What a visitor sends arrives.
    await visitor.getByLabel('Your name').fill('Ida');
    await visitor.getByLabel('Email or telephone').fill('ida@gesso.test');
    await visitor.getByLabel('What do you need, and when?').fill('Ten roses on Friday');
    await visitor.getByRole('button', { name: 'Send' }).click();
    await visitor.waitForLoadState();
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const at = `/api/editor/sites/${sites[0].id}/forms`;
    const { forms } = await call<{ forms: { id: string }[] }>(editor, 'GET', at);
    const messages = JSON.stringify(await call(editor, 'GET', `${at.replace(/forms$/, 'messages')}?form=${forms[0].id}`));
    return { before, folds: kinds(root).filter((kind) => kind === 'accordion').length, map, answer, scripts, arrived: messages.includes('Ten roses on Friday') };
  });
}
