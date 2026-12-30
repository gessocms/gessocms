// The brush beside the sign-in form, from the first run of a server to the second sign-in.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Browser, BrowserContextOptions, Page } from 'playwright-core';
import { freePort } from './parity.ts';

/** What somebody types on the way. None of it may reach the picture. */
export const TYPED = ['Ada Lovelace', 'ada@gesso.test', 'a-long-secret-of-ada', 'not-the-secret-of-ada', 'North Studio'];
/** The shape that the name of the site gives; see crates/gesso-core/src/brush_cases.json. */
export const SHAPE = 2153;

/** The module of the picture as the editor asks for it, and not as the one below does. */
const OWN = /\/assets\/brush\.js(?!\?real)/;
/** The module of the picture, with everything it is told written down. */
const SPY = `
import * as real from './brush.js?real';
const plain = (v) => (typeof v === 'function' ? 'a function' : v);
export function start(canvas, options) {
  const heard = (window.heard ??= []);
  heard.push(['start', options]);
  const live = real.start(canvas, options);
  return new Proxy(live, { get: (it, name) => (...told) => {
    heard.push([name, ...told.map(plain)]);
    if (name === 'done') told[1] = ((end) => () => { heard.push(['ended']); end(); })(told[1]);
    return it[name](...told);
  } });
}`;

/** Everything the picture was told so far, in order. */
export type Heard = [event: string, ...told: unknown[]][];

export interface Journey {
  setup: Heard;
  /** The status answer of a site nobody published. */
  status: Record<string, unknown>;
  refused: { heard: Heard; message: string; focus: string };
  /** `hit` is what a click would reach while the picture still covers the workspace. */
  entered: { heard: Heard; ms: number; hit: string[] };
  /** What the picture heard up to the screen that asks a member to set up two-step sign-in. */
  enrol: Heard;
  calm: { requests: string[]; lines: number; pictureAfter: number };
  /** The options the picture starts with when it loads late, and when motion is allowed again. */
  late: unknown;
  turned: { canvas: number; again: unknown };
  reset: { email: boolean; workspace: number; leaving: number; told: number; user: unknown };
  errors: string[];
}

export async function brushJourney(browser: Browser, bin: string): Promise<Journey> {
  const dir = mkdtempSync(join(tmpdir(), 'gesso-brush-'));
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
    await context.route(OWN, (route) => route.fulfill({ contentType: 'text/javascript', body: SPY }));
    const page = await context.newPage();
    page.on('pageerror', (error) => errors.push(error.message));
    page.on('console', (message) => {
      // The browser reports the refused password itself.
      if (message.type() === 'error' && !message.text().includes('401')) errors.push(message.text());
    });
    return page;
  };
  const heard = (page: Page) => page.evaluate(() => (window as unknown as { heard: Heard }).heard);
  const post = (page: Page, path: string, body: object, method = 'POST') =>
    page.evaluate(async ([path, body, method]) => {
      const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
      const headers = { 'content-type': 'application/json', 'x-csrf-token': csrf };
      const res = await fetch('/api/auth' + path, { method, headers, body });
      if (!res.ok) throw new Error(`${path}: ${res.status}`);
      return (await res.json()) as Record<string, unknown>;
    }, [path, JSON.stringify(body), method]);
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
    await first.locator('.brush.live').waitFor();
    await type(first, 'Your name', owner);
    await type(first, 'Email', email);
    await type(first, 'New password', password);
    await type(first, 'Confirm password', password);
    await first.getByRole('button', { name: 'Create account' }).click();
    await first.getByRole('button', { name: 'I’ve saved my key' }).click();
    await first.locator('.first-site .brush.live').waitFor();
    await type(first, 'Site name', site);
    // The picture of the screen before may say only now that it is over.
    await first.waitForFunction((shape) => (window as unknown as { heard: Heard }).heard.findLast(([event]) => event === 'shape')?.[1] === shape, SHAPE);
    const setup = await heard(first);
    await first.getByRole('radio', { name: 'Flowers' }).check();
    await first.getByRole('button', { name: 'Create site' }).click();
    await first.locator('.site-nav').waitFor();

    const { token } = await post(first, '/invites', { role: 'editor' });
    await post(first, '/two-factor/policy', { roles: ['editor'] }, 'PUT');
    const member = await visit();
    await member.goto(`${base}/editor/`);
    await member.locator('.brush.live').waitFor();
    await post(member, '/invite/accept', { token, name: 'Eve', email: 'eve@gesso.test', password });
    await member.context().clearCookies();
    await member.reload();
    await member.locator('.brush.live').waitFor();
    await type(member, 'Email', 'eve@gesso.test');
    await type(member, 'Password', password);
    await member.keyboard.press('Enter');
    await member.getByLabel('Current password').waitFor();
    await member.waitForTimeout(300);
    const enrol = await heard(member);

    const second = await visit();
    await second.goto(`${base}/editor/`);
    await second.locator('.brush.live').waitFor();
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
      const at = window as unknown as { extra?: number; hit: string[] };
      const { left, top, width, height } = document.querySelector('.signin form button')!.getBoundingClientRect();
      at.hit = [];
      let open = 0;
      const look = () => {
        if (document.querySelector('.leaving')) {
          at.hit.push(document.elementFromPoint(left + width / 2, top + height / 2)?.tagName ?? '');
        }
        if (!open && document.querySelector('.dashboard h1')) open = performance.now();
        if (open && !document.querySelector('.signin')) at.extra = performance.now() - open;
        else requestAnimationFrame(look);
      };
      look();
    });
    await second.keyboard.press('Enter');
    await second.waitForFunction(() => 'extra' in window);
    const { ms, hit } = await second.evaluate(() => {
      const { extra, hit } = window as unknown as { extra: number; hit: string[] };
      return { ms: extra, hit };
    });
    const entered = { heard: await heard(second), ms, hit };

    const third = await visit({ reducedMotion: 'reduce' });
    const requests: string[] = [];
    third.on('request', (request) => requests.push(new URL(request.url()).pathname));
    await third.goto(`${base}/editor/`);
    const drawn = third.locator('.brush.still path');
    await drawn.first().waitFor({ state: 'attached' });
    const lines = await drawn.count();
    await type(third, 'Email', email);
    await type(third, 'Password', password);
    await third.keyboard.press('Enter');
    await third.locator('.dashboard h1').waitFor();
    const pictureAfter = await third.locator('.signin').count();

    // The still picture is there while the script is on its way, and then comes to life.
    const slow = await visit();
    await slow.route(OWN, async (route) => {
      await new Promise((done) => setTimeout(done, 1500));
      await route.fallback();
    });
    await slow.goto(`${base}/editor/`);
    await slow.locator('.brush.still').waitFor();
    await slow.locator('.brush.live').waitFor();
    const late = (await heard(slow))[0][1];
    // Somebody asks the device for less motion while the brush is moving.
    await slow.emulateMedia({ reducedMotion: 'reduce' });
    await slow.locator('.brush.still path').first().waitFor({ state: 'attached' });
    const canvas = await slow.locator('.brush canvas').evaluate((it: HTMLCanvasElement) => it.width);
    await slow.emulateMedia({ reducedMotion: 'no-preference' });
    await slow.locator('.brush.live').waitFor();
    const turned = { canvas, again: (await heard(slow)).at(-1) };

    // The owner opens the reset link of somebody else in the same browser.
    const link = await second.evaluate(async () => {
      const headers = { 'content-type': 'application/json', 'x-csrf-token': /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '' };
      const { users }: { users: { id: string; email: string; role: string }[] } = await (await fetch('/api/auth/users')).json();
      const { id, email } = users.find((user) => user.role !== 'owner')!;
      const made = await fetch(`/api/auth/users/${id}/reset`, { method: 'POST', headers, body: '{"removeTwoFactor":true}' });
      return { email, token: ((await made.json()) as { token: string }).token };
    });
    await second.goto('about:blank');
    await second.goto(`${base}/editor/?reset#${link.token}`);
    await second.getByLabel('New password', { exact: true }).fill(password);
    await second.getByLabel('Confirm password').fill(password);
    await second.getByLabel('Confirm password').press('Enter');
    await second.getByRole('button', { name: 'Continue to sign in' }).click();
    await second.getByRole('heading', { name: 'Welcome back' }).waitFor();
    const reset = {
      email: (await second.getByLabel('Email').inputValue()) === link.email,
      workspace: await second.locator('.dashboard').count(),
      leaving: await second.locator('.signin.leaving').count(),
      told: (await heard(second)).filter(([event]) => event === 'done').length,
      user: await second.evaluate(async () => (await (await fetch('/api/auth/status')).json()).user),
    };
    return { setup, status, refused, entered, enrol, calm: { requests, lines, pictureAfter }, late, turned, reset, errors };
  } finally {
    await Promise.all(contexts.map((context) => context.close()));
    const gone = new Promise((done) => server.once('exit', done));
    server.kill();
    await gone;
    rmSync(dir, { recursive: true, force: true });
  }
}
