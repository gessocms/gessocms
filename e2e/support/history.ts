// The history of a page: what differs between any two versions, and single blocks that come back.
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';

type Block = { id: string; kind: string; props: Record<string, unknown>; children: Block[] };
export type Shot = (page: Page, name: string) => Promise<unknown>;

const each = (block: Block): Block[] => [block, ...block.children.flatMap(each)];

async function open(editor: Page) {
  await button(editor, 'Menu').click();
  await button(editor, 'History').click();
  const history = editor.getByRole('dialog', { name: 'History' });
  await history.getByRole('option').first().waitFor();
  return history;
}

/** Two blocks change, a third goes. One of the two comes back, by itself and undone again. */
export function someOfAVersion(browser: Browser, bin: string, shot: Shot = async () => {}) {
  return withSite(browser, bin, 'blog', async ({ base, editor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    const { id, siteId } = pages.find((page) => !page.slug)! as { id: string; siteId?: string };
    const site = siteId ?? (await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites')).sites[0].id;
    const path = `/api/editor/sites/${site}/pages/${id}`;
    const root = async () => (await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${id}`)).root;
    const words = async () => each(await root()).map(({ props }) => props.text).filter((text) => typeof text === 'string') as string[];
    const save = (patch: unknown) => call(editor, 'POST', `${path}/changes`, { patch, keep: true });
    const keep = (name: string) => call(editor, 'POST', `${path}/versions`, { name });

    const before = each(await root()).filter(({ kind, props }) => ['heading', 'text'].includes(kind) && typeof props.text === 'string');
    const [one, two, three] = [before[0], before[1], before[2]];
    await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
    await keep('Before the fair');
    await save([{ op: 'set', id: one.id, prop: 'text', value: 'First title' }, { op: 'set', id: two.id, prop: 'text', value: 'New words' }]);
    await keep('For the fair');
    await save([{ op: 'set', id: one.id, prop: 'text', value: 'Second title' }, { op: 'remove', id: three.id }]);
    const now = await words();

    await editor.goto(`${base}/editor/?page=${id}`);
    let history = await open(editor);
    // Between two versions, neither of them the one of now.
    await history.locator('li[role=option]', { hasText: 'For the fair' }).click();
    await button(history, 'Another version').click();
    const which = history.getByLabel('The other version');
    await which.selectOption({ label: (await which.locator('option').allInnerTexts()).find((text) => text.includes('Before the fair'))! });
    const marked = history.frameLocator('iframe').first();
    await marked.locator('ins').filter({ hasText: 'First title' }).waitFor();
    const second = await marked.getByText('Second title').count();
    await shot(editor, 'history-two');
    await button(history, 'Show both side by side').click();
    await history.frameLocator('iframe').nth(1).getByText('First title').waitFor();
    const sides = await history.locator('figcaption').allInnerTexts();
    // Each side has marks of its own, and the other one goes along with whoever scrolls.
    const [was, now2] = [0, 1].map((at) => history.frameLocator('iframe').nth(at));
    const marks = [await was.locator('del').first().innerText(), await now2.locator('ins').first().innerText()];
    const top = () => now2.locator('body').evaluate(() => Math.round(scrollY));
    const from = await top();
    await was.locator('body').evaluate(() => scrollBy(0, 150));
    await editor.waitForTimeout(300);
    const along = (await top()) - from;
    await shot(editor, 'history-sides');

    // One block of the oldest.
    await history.locator('li[role=option]', { hasText: 'Before the fair' }).click();
    await history.getByText('Put back some of it').click();
    const offered = await history.getByRole('checkbox').count();
    await history.getByRole('checkbox', { name: 'New words' }).check();
    await shot(editor, 'history-picks');
    await button(history, 'Put 1 block back').click();
    await history.waitFor({ state: 'detached' });
    await editor.getByText('What you chose is as it was').waitFor();
    const after = await words();
    await shot(editor, 'history-done');
    await button(editor, 'Undo').first().click();
    // `waitForFunction` does not wait for a condition that is a promise, so this asks until the way back is saved.
    let undone = await words();
    for (let i = 0; i < 100 && !undone.includes('New words'); i++) {
      await editor.waitForTimeout(100);
      undone = await words();
    }

    // The oldest is what visitors see, so with it nothing is left to publish.
    history = await open(editor);
    await history.locator('li[role=option]', { hasText: 'Before the fair' }).click();
    await button(history, 'Restore this version').click();
    await history.waitFor({ state: 'detached' });
    await editor.getByText('The older version is your draft').waitFor();
    const same = await editor.getByText('so there is nothing to publish').isVisible();
    return {
      second, sides, marks, along, offered, same,
      back: JSON.stringify(after) === JSON.stringify(now.map((text) => (text === 'New words' ? two.props.text : text))),
      undone: JSON.stringify(undone) === JSON.stringify(now),
    };
  });
}
