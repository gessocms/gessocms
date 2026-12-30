// The editor over a network: every request takes 40 ms longer and the line carries 20 Mbit/s.
import type { Browser, CDPSession, Frame, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';

/** Milliseconds until the content is on the screen, how many answers that took, and styles that came ahead and were not put on the page. */
export interface Opened { first: number; again: number; asked: number; askedAgain: number; twice: string[]; unused: string[] }

const AHEAD = ['/api/auth/status', '/api/auth/account', '/api/editor/items/', '/api/editor/pages/'];
const LINE = { offline: false, latency: 40, downloadThroughput: 20e6 / 8, uploadThroughput: 20e6 / 8 };

async function slow(page: Page): Promise<CDPSession> {
  const network = await page.context().newCDPSession(page);
  await network.send('Network.enable');
  await network.send('Network.emulateNetworkConditions', LINE);
  return network;
}

/** Waits until these words are on the screen and nothing grey stands for what is still on its way. Looks before each frame: `waitFor` of a locator looks only twice a second after a while. */
const shown = (page: Page | Frame, ...words: string[]) =>
  page.waitForFunction((words) => {
    const root = document.querySelector<HTMLElement>('main') ?? document.body;
    if (!root || root.querySelector('.g-skeleton')) return false;
    const typed = [...root.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')].map((field) => field.value);
    const text = [root.innerText, ...typed].join('\n');
    return words.every((word) => text.includes(word));
  }, words, { polling: 'raf', timeout: 30_000 });

/** The document that the canvas draws the page in. */
async function canvasOf(page: Page): Promise<Frame> {
  const is = (frame: Frame) => frame.url().includes('/canvas.html');
  return page.frames().find(is) ?? page.waitForEvent('framenavigated', { predicate: is });
}
const middle = (all: number[]) => all.sort((a, b) => a - b)[all.length >> 1];
/** For a limit: a busy computer only ever adds time, and an editor that got slower is slower in every round. */
export const fastest = (all: number[]) => Math.min(...all);

export interface Times { post: Opened; page: Opened; home: Opened; clicks: Record<string, number>; log: string[] }

/** Opens screens as somebody who has never been here and once more, and goes through the menu. The middle of `rounds`, or what `of` takes from them. */
export function overSlowLine(browser: Browser, bin: string, rounds = 3, trace = false, of = middle): Promise<Times> {
  return withSite(browser, bin, 'blog', async ({ base, editor, pages }) => {
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const { items } = await call<{ items: { id: string; data: { title: string } }[] }>(editor, 'GET', `/api/editor/collections/${posts}/items`);
    const { data } = await call<{ data: { body: string } }>(editor, 'GET', `/api/editor/items/${items[0].id}`);
    const words = /<p>([^<&]{12,40})/.exec(data.body)![1].trim();
    const log: string[] = [];
    // A closed editor asks nothing.
    await editor.goto('about:blank');
    const storageState = await editor.context().storageState();

    async function open(path: string, ready: (page: Page) => Promise<unknown>, name: string): Promise<Opened> {
      const found: { first: number[]; again: number[] } = { first: [], again: [] };
      let asked = 0, askedAgain = 0, unused: string[] = [];
      const twice = new Set<string>();
      for (let i = 0; i < rounds; i++) {
        const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, storageState });
        const page = await context.newPage();
        const network = await slow(page);
        let from = 0, count = 0;
        const kept = new Set<string>();
        const urls = new Map<string, [string, number]>();
        network.on('Network.requestWillBeSent', ({ requestId, request }) => {
          const url = request.url.replace(base, '');
          // What the first page asked for ahead is what the screen reads.
          if (AHEAD.some((path) => url.startsWith(path)) && [...urls.values()].some(([other]) => other === url)) twice.add(url);
          urls.set(requestId, [url, performance.now() - from]);
        });
        network.on('Network.requestServedFromCache', ({ requestId }) => kept.add(requestId));
        network.on('Network.responseReceived', ({ requestId, response }) => {
          if (response.fromDiskCache || kept.has(requestId) || !response.url.startsWith('http')) return;
          count++;
          const [url, at] = urls.get(requestId) ?? ['?', 0];
          if (trace && i === 0) log.push(`${name} ${Math.round(at)}-${Math.round(performance.now() - from)} ${response.status} ${url}`);
        });
        const once = async () => {
          count = 0;
          urls.clear();
          from = performance.now();
          await page.goto(base + path, { waitUntil: 'commit' });
          await ready(page);
          return Math.round(performance.now() - from);
        };
        found.first.push(await once());
        asked = count;
        await page.waitForTimeout(500);
        unused = await page.evaluate(() =>
          [...document.querySelectorAll('link[rel=preload][as=style]')].map((link) => link.getAttribute('href')!)
            .filter((href) => !document.querySelector(`link[rel=stylesheet][href="${href}"]`)));
        await page.goto('about:blank');
        if (trace && i === 0) log.push(`--- ${name} again`);
        found.again.push(await once());
        askedAgain = count;
        await context.close();
      }
      return { first: of(found.first), again: of(found.again), asked, askedAgain, twice: [...twice], unused };
    }

    async function click(): Promise<Record<string, number>> {
      const found: Record<string, number[]> = {};
      // The entry of the menu, and words of the screen that come from the server.
      const steps: [string, string][] = [
        ['Posts', items[0].data.title],
        ['Pages', '/about'],
        ['Media', 'Upload a file to start'],
        ['Design', 'Three colors to choose'],
        ['Settings', 'Where visitors find this site'],
        ['Home', 'Put your site online'],
      ];
      for (let i = 0; i < rounds; i++) {
        const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, storageState });
        const page = await context.newPage();
        const network = await slow(page);
        let from = 0, now = '';
        if (trace && i === 0) network.on('Network.requestWillBeSent', ({ request }) => log.push(`click ${now} ${Math.round(performance.now() - from)} ${request.url.replace(base, '')}`));
        await page.goto(base + '/editor/');
        await page.getByRole('navigation').first().waitFor();
        await page.waitForTimeout(2000);
        for (const [name, words] of steps) {
          const link = page.getByRole('navigation').first().getByRole('link', { name, exact: true });
          now = name;
          from = performance.now();
          await link.click();
          await shown(page, words);
          (found[name] ??= []).push(Math.round(performance.now() - from));
          await page.waitForTimeout(300);
        }
        await context.close();
      }
      return Object.fromEntries(Object.entries(found).map(([name, all]) => [name, of(all)]));
    }

    return {
      post: await open(`/editor/?item=${items[0].id}`, (page) => shown(page, items[0].data.title, words), 'post'),
      page: await open(`/editor/?page=${pages.find((page) => !page.slug)!.id}`, async (page) => shown(await canvasOf(page), 'Look after what you have.'), 'page'),
      home: await open('/editor/', (page) => shown(page, 'Put your site online'), 'home'),
      clicks: await click(),
      log,
    };
  });
}
