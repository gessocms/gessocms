// The ring beside the sign-in form, from the first run of a server to the second sign-in.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Browser, BrowserContextOptions, Page } from 'playwright-core';
import { freePort } from './parity.ts';

/** What somebody types on the way. None of it may reach the picture. */
export const TYPED = ['Ada Lovelace', 'ada@gesso.test', 'a-long-secret-of-ada', 'not-the-secret-of-ada', 'North Studio'];
/** The shape that the name of the site gives; see crates/gesso-core/src/ring_cases.json. */
export const SHAPE = 2153;

/** The module of the picture, with everything it is told written down. */
const SPY = `
import * as real from './ring.js?real';
const plain = (v) => (typeof v === 'function' ? 'a function' : v);
export function start(canvas, options) {
  const heard = (window.heard ??= []);
  heard.push(['start', options]);
  const live = real.start(canvas, options);
  return new Proxy(live, { get: (it, name) => (...told) => { heard.push([name, ...told.map(plain)]); return it[name](...told); } });
}`;

/** Everything the picture was told so far, in order. */
export type Heard = [event: string, ...told: unknown[]][];

export interface Journey {
  setup: Heard;
  /** The status answer of a site nobody published. */
  status: Record<string, unknown>;
  refused: { heard: Heard; message: string; focus: string };
  entered: { heard: Heard; ms: number };
  calm: { requests: string[]; lines: number; pictureAfter: number };
  errors: string[];
}

export async function ringJourney(browser: Browser, bin: string): Promise<Journey> {
  const dir = mkdtempSync(join(tmpdir(), 'gesso-ring-'));
  const port = await freePort();
  const base = `http://localhost:${port}`;
  const server = spawn(bin, ['--data-dir', dir, '--addr', `127.0.0.1:${port}`, '--origin', base], { stdio: 'ignore' });
  const errors: string[] = [];
  const contexts: { close(): Promise<void> }[] = [];
  /** A browser that was never here before. */
  const visit = async (options: BrowserContextOptions = {}): Promise<Page> => {
    const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...options });
    contexts.push(context);
    await context.route((url) => url.hostname !== 'localhost', (route) => route.abort());
    await context.route('**/assets/ring.js', (route) => route.fulfill({ contentType: 'text/javascript', body: SPY }));
    const page = await context.newPage();
    page.on('pageerror', (error) => errors.push(error.message));
    page.on('console', (message) => {
      // The browser reports the refused password itself.
      if (message.type() === 'error' && !message.text().includes('401')) errors.push(message.text());
    });
    return page;
  };
  const heard = (page: Page) => page.evaluate(() => (window as unknown as { heard: Heard }).heard);
  const type = (page: Page, label: string, text: string) => page.getByLabel(label).pressSequentially(text);
  const [owner, email, password, wrong, site] = TYPED;
  try {
    for (let i = 0; ; i++) {
      if (await fetch(`${base}/healthz`).then((res) => res.ok, () => false)) break;
      if (i > 100) throw new Error('the server never started');
      await new Promise((done) => setTimeout(done, 100));
    }

    const first = await visit();
    await first.goto(`${base}/editor/`);
    await first.locator('.ring.live').waitFor();
    await type(first, 'Your name', owner);
    await type(first, 'Email', email);
    await type(first, 'New password', password);
    await type(first, 'Confirm password', password);
    await first.getByRole('button', { name: 'Create account' }).click();
    await first.getByRole('button', { name: 'I’ve saved my key' }).click();
    await first.locator('.first-site .ring.live').waitFor();
    await type(first, 'Site name', site);
    await first.waitForFunction((shape) => (window as unknown as { heard: Heard }).heard.at(-1)?.[1] === shape, SHAPE);
    const setup = await heard(first);
    await first.getByRole('button', { name: 'Create site' }).click();
    await first.locator('iframe[title="Page canvas"]').waitFor();

    const second = await visit();
    await second.goto(`${base}/editor/`);
    await second.locator('.ring.live').waitFor();
    const status = await second.evaluate(() => fetch('/api/auth/status').then((res) => res.json()));
    await type(second, 'Email', email);
    await type(second, 'Password', wrong);
    await second.keyboard.press('Enter');
    const message = (await second.getByRole('alert').textContent()) ?? '';
    const focus = await second.evaluate(() => document.activeElement?.getAttribute('autocomplete') ?? '');
    const refused = { heard: await heard(second), message, focus };

    await second.getByLabel('Password').fill('');
    await type(second, 'Password', password);
    await second.evaluate(() => {
      const at = window as unknown as { extra?: number };
      let open = 0;
      const look = () => {
        if (!open && document.querySelector('.dashboard h1')) open = performance.now();
        if (open && !document.querySelector('.signin')) at.extra = performance.now() - open;
        else requestAnimationFrame(look);
      };
      look();
    });
    await second.keyboard.press('Enter');
    await second.waitForFunction(() => 'extra' in window);
    const ms = await second.evaluate(() => (window as unknown as { extra: number }).extra);
    const entered = { heard: await heard(second), ms };

    const third = await visit({ reducedMotion: 'reduce' });
    const requests: string[] = [];
    third.on('request', (request) => requests.push(new URL(request.url()).pathname));
    await third.goto(`${base}/editor/`);
    const drawn = third.locator('.ring.still ellipse');
    await drawn.first().waitFor({ state: 'attached' });
    const lines = await drawn.count();
    await type(third, 'Email', email);
    await type(third, 'Password', password);
    await third.keyboard.press('Enter');
    await third.locator('.dashboard h1').waitFor();
    const pictureAfter = await third.locator('.signin').count();
    return { setup, status, refused, entered, calm: { requests, lines, pictureAfter }, errors };
  } finally {
    await Promise.all(contexts.map((context) => context.close()));
    const gone = new Promise((done) => server.once('exit', done));
    server.kill();
    await gone;
    rmSync(dir, { recursive: true, force: true });
  }
}
