// What a visitor with a dark device reads on the pages that come with the app.
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import type { Browser } from 'playwright-core';
import { call, publishAndVisit, withSite, type SITES } from './parity.ts';

type Hard = { target: unknown[]; html: string; any: { message: string }[] };
type Axe = { axe: { run(options: object): Promise<{ violations: { nodes: Hard[] }[] }> } };

/** Turn on dark mode for a new site as it is, and name every text that is hard to read there, or in its light look. */
export function hardToRead(browser: Browser, bin: string, name: (typeof SITES)[number], shots?: string): Promise<{ looked: number; hard: string[] }> {
  const axe = readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'), 'utf8');
  return withSite(browser, bin, name, async (site) => {
    const { base, editor, visitor, pages } = site;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const address = `/api/editor/sites/${sites[0].id}/design`;
    const { revision, own } = await call<{ revision: number; own: object }>(editor, 'GET', address);
    await call(editor, 'PUT', address, { revision, own: { ...own, dark: 'device' } });
    for (const page of pages) {
      const { drafts } = await call<{ drafts?: { id: string }[] }>(editor, 'GET', `/api/editor/pages/${page.id}/checks`);
      await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`, { with: (drafts ?? []).map((draft) => draft.id) });
    }
    for (const page of pages) await publishAndVisit(site, page);
    await visitor.setViewportSize({ width: 1280, height: 900 });
    const hard: string[] = [];
    let looked = 0;
    for (const page of pages) {
      const path = page.slug ? `/${page.slug}/` : '/';
      for (const colorScheme of ['light', 'dark'] as const) {
        await visitor.emulateMedia({ colorScheme });
        await visitor.goto(base + path);
        await visitor.evaluate(`window.axe || (() => { ${axe} })()`);
        const found = await visitor.evaluate(async () => (await (globalThis as unknown as Axe).axe.run({ runOnly: ['color-contrast'], iframes: false })).violations.flatMap(({ nodes }) => nodes.map(({ target, html, any }) => `${target.join(' ')} ${html.slice(0, 160)} ${any[0]?.message}`)));
        const paper = await visitor.evaluate(() => getComputedStyle(document.body).backgroundColor);
        if (shots) await visitor.screenshot({ path: `${shots}/${name.replaceAll(' ', '-')}-${page.slug.replaceAll('/', '-') || 'home'}-${colorScheme}.png`, fullPage: true });
        looked += 1;
        hard.push(...found.map((line) => `${path} ${colorScheme} on ${paper}: ${line}`));
      }
    }
    return { looked, hard };
  });
}
