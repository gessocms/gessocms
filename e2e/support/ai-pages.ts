// Pages in the style of what AI builders hand out, imported and compared with what they were at three widths.
// The pages in ai-pages/ are ours. They hold what such pages have in common, and nothing of anybody's.
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { extname, join, relative } from 'node:path';
import type { Browser, Page } from 'playwright-core';
import { call, compareOpen, withSite } from './parity.ts';
import { zipStore } from './zip.ts';

type Shot = (page: Page, name: string) => Promise<unknown>;
const DIR = join(import.meta.dirname, 'ai-pages');
/** Many pages change at 768. Blocks change just above it, so the middle one is below. */
export const WIDTHS = [1440, 760, 390];
const TYPES: Record<string, string> = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.png': 'image/png' };

const files = (dir: string): string[] => readdirSync(dir).flatMap((name) => (statSync(join(dir, name)).isDirectory() ? files(join(dir, name)) : [relative(DIR, join(dir, name))]));

/** What the page needs and what is not kept in the repository: a picture of one color for each name. */
async function pictures(page: Page, names: string[]): Promise<Map<string, Buffer>> {
  const made = new Map<string, Buffer>();
  for (const [i, name] of names.entries()) {
    const data = await page.evaluate((hue) => {
      const canvas = Object.assign(document.createElement('canvas'), { width: 1200, height: 900 });
      const pen = canvas.getContext('2d')!;
      pen.fillStyle = `hsl(${hue} 35% 55%)`;
      pen.fillRect(0, 0, 1200, 900);
      return canvas.toDataURL('image/png').split(',')[1];
    }, i * 47);
    made.set(name, Buffer.from(data, 'base64'));
  }
  return made;
}

interface Piece { text: string; x: number; size: number; weight: string; color: number[]; back: number[]; family: string }
interface Seen { pieces: Piece[]; height: number; wide: number; pictures: number; icons: number; links: number; fields: number }

/** Every visible piece of text with how it looks, and what else there is to see. */
const look = (page: Page): Promise<Seen> => page.evaluate(() => {
  const paint = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })!;
  const rgb = (color: string) => {
    paint.clearRect(0, 0, 1, 1);
    paint.fillStyle = color;
    paint.fillRect(0, 0, 1, 1);
    return [...paint.getImageData(0, 0, 1, 1).data];
  };
  const visible = (el: Element) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
  const back = (el: Element | null): number[] => {
    for (; el; el = el.parentElement) {
      const { backgroundColor, backgroundImage } = getComputedStyle(el);
      const first = /(?:rgba?|oklch|hsla?|color)\([^()]*\)/.exec(backgroundImage);
      if (first) return rgb(first[0]);
      const color = rgb(backgroundColor);
      if (color[3] > 127) return color;
    }
    return [255, 255, 255, 255];
  };
  const pieces: Piece[] = [];
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    const el = walk.currentNode.parentElement!;
    const text = walk.currentNode.textContent!.replace(/\s+/g, ' ').trim();
    if (!text || /^(script|style|noscript|option)$/i.test(el.tagName) || !visible(el)) continue;
    const range = document.createRange();
    range.selectNodeContents(walk.currentNode);
    const box = range.getBoundingClientRect();
    if (box.width < 1 || box.right < 0 || box.left > innerWidth) continue;
    const style = getComputedStyle(el);
    pieces.push({ text, x: box.x, size: parseFloat(style.fontSize), weight: style.fontWeight, color: rgb(style.color), back: back(el), family: style.fontFamily.split(',')[0].replace(/["']/g, '').toLowerCase() });
  }
  const count = (what: string) => [...document.querySelectorAll(what)].filter((el) => visible(el) && el.getBoundingClientRect().width > 0).length;
  return {
    pieces, height: document.documentElement.scrollHeight, wide: document.documentElement.scrollWidth - innerWidth,
    pictures: count('img'), icons: count('svg'), links: count('a[href]'), fields: count('input:not([type=hidden]), textarea, select'),
  };
});

const words = (pieces: { text: string }[]) => pieces.flatMap(({ text }) => text.toLowerCase().match(/[\p{L}\p{N}€$]+/gu) ?? []);
const near = (a: number[], b: number[]) => a.every((v, i) => Math.abs(v - b[i]) <= 16);

/** Shares in percent. `extra` are words that nobody saw before. */
export interface Loss { lost: number; extra: number; size: number; weight: number; color: number; back: number; place: number; height: number; wide: number; pictures: string; icons: string; links: string; fields: string }

function compare(was: Seen, is: Seen): Loss {
  const left = new Map<string, number>();
  for (const word of words(is.pieces)) left.set(word, (left.get(word) ?? 0) + 1);
  const all = words(was.pieces);
  const lost = all.filter((word) => {
    const n = left.get(word) ?? 0;
    if (n) left.set(word, n - 1);
    return !n;
  }).length;
  const rest = [...left.values()].reduce((sum, n) => sum + n, 0);
  const open = [...is.pieces];
  const pairs = was.pieces.flatMap((piece) => {
    // A text may stand in one piece with its neighbours now.
    let i = open.findIndex(({ text }) => text === piece.text);
    if (i < 0) i = open.findIndex(({ text }) => text.includes(piece.text));
    return i < 0 ? [] : [[piece, open[i].text === piece.text ? open.splice(i, 1)[0] : open[i]] as const];
  });
  const share = (same: (a: Piece, b: Piece) => boolean) => Math.round((100 * pairs.filter(([a, b]) => same(a, b)).length) / Math.max(1, was.pieces.length));
  return {
    lost: Math.round((100 * lost) / Math.max(1, all.length)), extra: Math.round((100 * rest) / Math.max(1, all.length)),
    size: share((a, b) => Math.abs(a.size - b.size) <= 1), weight: share((a, b) => a.weight === b.weight), color: share((a, b) => near(a.color, b.color)),
    back: share((a, b) => near(a.back, b.back)), place: share((a, b) => Math.abs(a.x - b.x) <= 16),
    height: Math.round((100 * is.height) / was.height), wide: Math.max(0, is.wide - Math.max(0, was.wide)),
    pictures: `${is.pictures}/${was.pictures}`, icons: `${is.icons}/${was.icons}`, links: `${is.links}/${was.links}`, fields: `${is.fields}/${was.fields}`,
  };
}

export interface Imported { status: number; losses: Record<string, Loss[]>; canvas: string[]; warnings: { path: string; kind: string; detail: string }[]; message?: string }

/** Import every page, publish it, and compare it with itself. */
export function importAiPages(browser: Browser, bin: string, shot: Shot = async () => {}, only?: string): Promise<Record<string, Imported>> {
  return withSite(browser, bin, 'blank', async ({ base, editor, visitor }) => {
    const all = files(DIR);
    const pages = all.filter((name) => /^[^/]+\.html$/.test(name) && (!only || name === `${only}.html`));
    const named = [...new Set(pages.flatMap((name) => [readFileSync(join(DIR, name), 'utf8')]).join().match(/\w[\w/]*\.png/g))];
    const drawn = await pictures(editor, named);
    const found: Record<string, Imported> = {};
    const context = await browser.newContext({ bypassCSP: true });
    await context.route('**/*', (route) => {
      const { hostname, pathname } = new URL(route.request().url());
      const name = pathname.slice(1);
      if (hostname !== 'original.localhost') return route.abort();
      const body = drawn.get(name) ?? (existsSync(join(DIR, name)) ? readFileSync(join(DIR, name)) : undefined);
      return body ? route.fulfill({ body, contentType: TYPES[extname(name)] }) : route.fulfill({ status: 404 });
    });
    const original = await context.newPage();
    try {
      for (const file of pages) {
        const name = file.replace('.html', '');
        const own = [...all.filter((other) => other === file || other.startsWith(name + '/')).map((path) => ({ name: path, data: readFileSync(join(DIR, path)) })), ...[...drawn].filter(([path]) => path.startsWith(name + '/')).map(([path, data]) => ({ name: path, data }))];
        const answer = await editor.evaluate(async (data) => {
          const body = new FormData();
          body.set('file', new File([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], 'site.zip', { type: 'application/zip' }));
          const csrf = /gesso_csrf=([^;]*)/.exec(document.cookie)?.[1] ?? '';
          const res = await fetch('/api/editor/import', { method: 'POST', headers: { 'x-csrf-token': csrf }, body });
          return { status: res.status, body: await res.json() as { pages?: { id: string }[]; warnings?: Imported['warnings']; message?: string } };
        }, zipStore(own).toString('base64'));
        found[name] = { status: answer.status, losses: {}, canvas: [], warnings: answer.body.warnings ?? [], message: answer.body.message };
        const id = answer.body.pages?.[0]?.id;
        if (!id) continue;
        await call(editor, 'POST', `/api/editor/pages/${id}/publish`);
        for (let i = 0; (await visitor.goto(`${base}/${name}/`))?.status() !== 200; i++) {
          if (i > 50) throw new Error(`${name} was not published`);
          await visitor.waitForTimeout(100);
        }
        await original.goto(`http://original.localhost/${file}`);
        // What the script of a builder on another server would have made of the class names.
        const reference = join(DIR, `${name}.reference.css`);
        if (existsSync(reference)) await original.addStyleTag({ content: readFileSync(reference, 'utf8') });
        for (const width of WIDTHS) {
          for (const page of [original, visitor]) await page.setViewportSize({ width, height: 900 });
          await original.waitForTimeout(900);
          (found[name].losses[width] ??= []).push(compare(await look(original), await look(visitor)));
          await shot(original, `${name}-${width}-was`);
          await shot(visitor, `${name}-${width}-is`);
        }
        // Whoever goes on with the page in the editor sees the same.
        await editor.goto(`${base}/editor/?page=${id}#design`);
        await compareOpen({ editor, visitor }, name, { compared: 0, problems: found[name].canvas });
      }
      return found;
    } finally {
      await context.close();
    }
  });
}
