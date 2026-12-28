// What somebody who runs a server does: move a site to an empty one and back, and let people in without their password.
import { createHmac } from 'node:crypto';
import { createServer, type AddressInfo } from 'node:net';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Browser, BrowserContext, Page } from 'playwright-core';
import { call, upload, withServer } from './parity.ts';
import { button } from './screens.ts';

export type Look = (name: string, page: Page) => Promise<unknown>;
const OWNER = { name: 'Olga', email: 'olga@gesso.test', password: 'e2e-owner-password' };
const NEXT = 'e2e-another-password';

/** The code of an authenticator app. `step` is how many times 30 seconds have passed since 1970. */
function codeOf(secret: string, step: number): string {
  const letters = [...secret.replace(/[\s=]/g, '')].map((c) => 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'.indexOf(c).toString(2).padStart(5, '0')).join('');
  const key = Buffer.from(letters.match(/.{8}/g)!.map((byte) => parseInt(byte, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(step));
  const mac = createHmac('sha1', key).update(counter).digest();
  return String((mac.readUInt32BE(mac[19] & 15) & 0x7fffffff) % 1e6).padStart(6, '0');
}
const step = () => Math.floor(Date.now() / 30_000);

/** An app never takes a code twice, so each one waits for its turn. */
function authenticator(secret: string) {
  let last = 0;
  return async () => {
    while (step() < last) await new Promise((done) => setTimeout(done, 250));
    last = Math.max(step(), last) + 1;
    return codeOf(secret, last - 1);
  };
}

async function visit(context: BrowserContext, base: string, path = '/editor/'): Promise<Page> {
  await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
  const page = await context.newPage();
  await page.goto(base + path);
  return page;
}

async function withPasskey(page: Page) {
  const wire = await page.context().newCDPSession(page);
  await wire.send('WebAuthn.enable');
  await wire.send('WebAuthn.addVirtualAuthenticator', {
    options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
}

async function signIn(page: Page, password: string, code?: () => Promise<string>) {
  await page.getByLabel('Email').fill(OWNER.email);
  await page.getByLabel('Password', { exact: true }).fill(password);
  await button(page, 'Sign in').click();
  if (code) {
    await page.getByLabel('Code').fill(await code());
    await button(page, 'Sign in').click();
  }
  await page.locator('.site-nav').waitFor();
}

/** What has to be the same wherever the site is. */
async function inventory(page: Page, picture: string) {
  const { sites } = await call<{ sites: { name: string }[] }>(page, 'GET', '/api/editor/sites');
  const { pages } = await call<{ pages: { id: string; slug: string }[] }>(page, 'GET', '/api/editor/pages');
  const { items } = await call<{ items: { id: string }[] }>(page, 'GET', '/api/editor/media');
  const { keys } = await call<{ keys: { label: string }[] }>(page, 'GET', '/api/auth/account');
  const bytes = await page.evaluate(async (src) => {
    const res = await fetch(src);
    const sum = await crypto.subtle.digest('SHA-256', await res.arrayBuffer());
    return `${res.status} ${[...new Uint8Array(sum)].map((n) => n.toString(16)).join('')}`;
  }, picture);
  return { sites: sites.map((s) => s.name), pages: pages.map((p) => `${p.id} ${p.slug}`).sort(), media: items.map((m) => m.id).sort(), keys: keys.map((k) => k.label), bytes };
}

/** Everything on the first screen, up to the sign-in at the new place. */
async function moveIn(page: Page, archive: string, look: Look, name: string) {
  await button(page, 'Move a site here or restore a backup').click();
  await page.getByRole('heading', { name: 'Move a site here or restore a backup' }).waitFor();
  await look(name + '-start', page);
  await page.getByLabel('Backup', { exact: true }).setInputFiles(archive);
  await page.getByRole('heading', { name: /^Move .* here\?$/ }).waitFor();
  await look(name + '-report', page);
  const said = await page.locator('.signin form').innerText();
  await button(page, 'Move it here').click();
  await page.getByRole('heading', { name: 'Welcome back' }).waitFor({ timeout: 60_000 });
  return said;
}

export interface Moved {
  before: Awaited<ReturnType<typeof inventory>>;
  there: Awaited<ReturnType<typeof inventory>>;
  back: Awaited<ReturnType<typeof inventory>>;
  /** What the first screen says about what came. */
  said: string;
  /** Somebody signs in with the passkey they made at the other server. */
  passkey: boolean;
  /** The first server after everything was deleted there. */
  emptied: { setupRequired: boolean; picture: number };
  errors: string[];
}

/** From one empty data folder to another and back, on the screen, with a picture, a password, a second step and a passkey. */
export async function moveAndBack(browser: Browser, bin: string, look: Look = async () => {}): Promise<Moved> {
  const files = mkdtempSync(join(tmpdir(), 'gesso-moving-'));
  const errors: string[] = [];
  const contexts: BrowserContext[] = [];
  const open = async (base: string) => {
    contexts.push(await browser.newContext({ viewport: { width: 1440, height: 900 }, acceptDownloads: true }));
    const page = await visit(contexts.at(-1)!, base);
    page.on('pageerror', (error) => errors.push(error.message));
    page.on('dialog', (dialog) => void dialog.accept());
    return page;
  };
  const packed = async (page: Page, name: string) => {
    await page.goto(new URL('/editor/?tab=Backups', page.url()).href);
    await button(page, 'Make a backup for another server').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Your password').fill(OWNER.password);
    const [download] = await Promise.all([page.waitForEvent('download'), button(dialog, 'Make the backup').click()]);
    await page.getByText('with the key', { exact: true }).first().waitFor();
    const path = join(files, name);
    await download.saveAs(path);
    return path;
  };
  try {
    return await withServer(bin, (one) => withServer(bin, async (two) => {
      const a = await open(one);
      await withPasskey(a);
      await call(a, 'POST', '/api/auth/setup', OWNER);
      await call(a, 'POST', '/api/editor/pages', { title: 'Home', slug: '', starter: 'journal' });
      const picture = (await upload(a)).src;
      const { secret } = await call<{ secret: string }>(a, 'POST', '/api/auth/two-factor/begin', { currentPassword: OWNER.password });
      const code = authenticator(secret);
      await call(a, 'POST', '/api/auth/two-factor/enable', { code: await code() });
      await a.goto(`${one}/editor/?tab=Account`);
      await a.getByRole('button', { name: /^Passkeys/ }).click();
      await button(a, 'Add passkey').click();
      await a.getByLabel('Passkey name').fill('Key of Olga');
      await a.getByLabel('Current password').fill(OWNER.password);
      await button(a, 'Add passkey').last().click();
      await a.getByText('Passkey added').waitFor();
      const before = await inventory(a, picture);
      const first = await packed(a, 'one.tar.gz');
      await look('backups', a);

      const b = await open(two);
      const said = await moveIn(b, first, look, 'move');
      await signIn(b, OWNER.password, code);
      const there = await inventory(b, picture);

      // Both are at localhost, so the passkey belongs to both.
      await a.evaluate(async () => {
        const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
        await fetch('/api/auth/logout', { method: 'POST', headers: { 'content-type': 'application/json', 'x-csrf-token': csrf }, body: '{}' });
      });
      await a.goto(`${two}/editor/`);
      await button(a, 'Sign in with a passkey').click();
      await button(a, 'Sign in with passkey').click();
      const passkey = await a.locator('.site-nav').waitFor().then(() => true, () => false);

      await a.goto(`${one}/editor/`);
      await signIn(a, OWNER.password, code);
      await a.goto(`${one}/editor/?tab=Backups`);
      await button(a, 'Delete everything').click();
      const dialog = a.getByRole('dialog');
      await dialog.getByLabel('Name of the site').fill(before.sites[0]);
      await dialog.getByLabel('Your password').fill(OWNER.password);
      await look('erase', a);
      await button(dialog, 'Delete everything').click();
      await a.getByRole('heading', { name: 'Everything is being deleted' }).waitFor();
      await look('erased', a);
      const empty = async () => (await fetch(`${one}/api/auth/status`).then((r) => r.json()).catch(() => ({ setupRequired: false }))) as { setupRequired: boolean };
      for (let i = 0; !(await empty()).setupRequired && i < 100; i++) await a.waitForTimeout(100);
      const emptied = { ...(await empty()), picture: (await fetch(one + picture)).status };

      const second = await packed(b, 'two.tar.gz');
      const c = await open(one);
      await moveIn(c, second, async () => {}, 'back');
      await signIn(c, OWNER.password, code);
      return { before, there, back: await inventory(c, picture), said, passkey, emptied: { setupRequired: emptied.setupRequired, picture: emptied.picture }, errors };
    }));
  } finally {
    for (const context of contexts) await context.close();
    rmSync(files, { recursive: true, force: true });
  }
}

export interface Restored {
  /** Addresses of the pages: after the backup and a change, after restoring it, and after restoring what was there before that. */
  pages: string[][];
  /** What the dialog says before anything happens. */
  said: string;
  /** After a wrong password. */
  refused: string;
  errors: string[];
}

/** On a server with nothing on it: a backup, a change, back to the backup in the browser, and back to the change from a file. */
export async function restoreHere(browser: Browser, base: string, look: Look = async () => {}): Promise<Restored> {
  const files = mkdtempSync(join(tmpdir(), 'gesso-restoring-'));
  const errors: string[] = [];
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, acceptDownloads: true });
  try {
    const page = await visit(context, base);
    page.on('pageerror', (error) => errors.push(error.message));
    await call(page, 'POST', '/api/auth/setup', OWNER);
    const titles = async () => (await call<{ pages: { slug: string }[] }>(page, 'GET', '/api/editor/pages')).pages.map((p) => `/${p.slug}`).sort();
    await call(page, 'POST', '/api/editor/pages', { title: 'Home', slug: '', starter: 'blank' });
    await call(page, 'POST', '/api/editor/backups', {});
    await call(page, 'POST', '/api/editor/pages', { title: 'Later', slug: 'later' });
    const pages = [await titles()];
    await page.goto(`${base}/editor/?tab=Backups`);
    await look('list', page);
    await page.getByRole('button', { name: /^Restore the backup from/ }).click();
    const dialog = page.getByRole('dialog');
    const password = dialog.getByLabel('Your password');
    await password.fill('not-the-password');
    const said = await dialog.innerText();
    await look('dialog', page);
    await button(dialog, 'Restore the whole site').click();
    const refused = await dialog.getByRole('alert').innerText();
    await look('refused', page);
    await password.fill(OWNER.password);
    await button(dialog, 'Restore the whole site').click();
    await dialog.getByText('The server starts again').waitFor();
    await look('away', page);
    await page.getByRole('heading', { name: 'Welcome back' }).waitFor({ timeout: 60_000 });
    await signIn(page, OWNER.password);
    pages.push(await titles());

    // The newest of the two is what was there before.
    await page.goto(`${base}/editor/?tab=Backups`);
    await page.getByRole('button', { name: /^Restore the backup from/ }).nth(1).waitFor();
    const [download] = await Promise.all([page.waitForEvent('download'), page.getByRole('link', { name: 'Download' }).first().click()]);
    const path = join(files, 'now.tar.gz');
    await download.saveAs(path);
    await page.getByLabel('Backup to restore').setInputFiles(path);
    await password.fill(OWNER.password);
    await button(dialog, 'Restore the whole site').click();
    await page.getByRole('heading', { name: 'Welcome back' }).waitFor({ timeout: 60_000 });
    await signIn(page, OWNER.password);
    pages.push(await titles());
    return { pages, said, refused, errors };
  } finally {
    await context.close();
    rmSync(files, { recursive: true, force: true });
  }
}

/** A mail server that keeps what it gets, on this computer only. */
async function mailbox(): Promise<{ port: number; mails: string[]; close: () => void }> {
  const mails: string[] = [];
  const server = createServer((socket) => {
    let body: string[] | undefined;
    let rest = '';
    const say = (line: string) => socket.write(line + '\r\n');
    say('220 localhost');
    socket.on('error', () => {});
    socket.on('data', (data) => {
      const lines = (rest + data.toString('utf8')).split('\r\n');
      rest = lines.pop()!;
      for (const line of lines) {
        if (body) {
          if (line !== '.') { body.push(line); continue; }
          const text = body.join('\r\n');
          mails.push(/quoted-printable/i.test(text) ? Buffer.from(text.replace(/=\r\n/g, '').replace(/=([0-9A-F]{2})/g, (_, hex: string) => String.fromCharCode(parseInt(hex, 16))), 'latin1').toString('utf8') : text);
          body = undefined;
          say('250 kept');
        } else if (/^DATA/i.test(line)) { body = []; say('354 go on'); }
        else if (/^QUIT/i.test(line)) { say('221 bye'); socket.end(); }
        else say('250 ok');
      }
    });
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return { port: (server.address() as AddressInfo).port, mails, close: () => server.close() };
}

export interface Hosted {
  /** The same words for an address with an account and for one without. */
  told: [known: string, stranger: string];
  mails: number;
  about: string;
  /** What somebody from support may open, and what they are refused. */
  menu: string[];
  refused: number;
  did: string;
  ended: boolean;
  closed: { visitors: number; refused: string; opened: number };
  errors: string[];
}

/** A forgotten password, a helper who comes for an hour, and a site that is closed for a while. */
export async function runAServer(browser: Browser, bin: string, look: Look = async () => {}): Promise<Hosted> {
  const post = await mailbox();
  const contexts: BrowserContext[] = [];
  const errors: string[] = [];
  const open = async (base: string, path?: string) => {
    contexts.push(await browser.newContext({ viewport: { width: 1440, height: 900 } }));
    const page = await visit(contexts.at(-1)!, base, path);
    page.on('pageerror', (error) => errors.push(error.message));
    page.on('dialog', (dialog) => void dialog.accept());
    return page;
  };
  const mail = async (about: string) => {
    for (let i = 0; i < 200; i++) {
      const found = post.mails.find((each) => each.includes(about));
      if (found) return found;
      await new Promise((done) => setTimeout(done, 100));
    }
    throw new Error(`no mail about “${about}”`);
  };
  try {
    return await withServer(bin, async (base) => {
      const owner = await open(base);
      await call(owner, 'POST', '/api/auth/setup', OWNER);
      const home = await call<{ id: string }>(owner, 'POST', '/api/editor/pages', { title: 'Home', slug: '', starter: 'journal' });
      await call(owner, 'POST', `/api/editor/pages/${home.id}/publish`);
      const { secret } = await call<{ secret: string }>(owner, 'POST', '/api/auth/two-factor/begin', { currentPassword: OWNER.password });
      const code = authenticator(secret);
      await call(owner, 'POST', '/api/auth/two-factor/enable', { code: await code() });
      await owner.goto(`${base}/editor/?tab=Mail`);
      await owner.getByText('Mail comes from').waitFor();
      await look('mail', owner);
      await owner.goto(`${base}/editor/?tab=Team`);
      await button(owner, 'Sessions and identity provider').click();
      await owner.getByText('Forgotten passwords').waitFor();
      await look('rules', owner);

      // Somebody who forgot it, and somebody who only guesses addresses.
      const person = await open(base);
      const ask = async (address: string) => {
        await button(person, 'Forgot your password?').click();
        await person.getByLabel('Email').fill(address);
        await look('forgot', person);
        await button(person, 'Send me a link').click();
        await person.getByRole('heading', { name: 'Look into your mail' }).waitFor();
        await look('forgot-sent', person);
        const said = (await person.getByRole('status').innerText()).replace(address, 'THIS ADDRESS');
        await button(person, 'Back to sign in').click();
        return said;
      };
      const told: Hosted['told'] = [await ask(OWNER.email), await ask('nobody@gesso.test')];
      const link = /http:\/\/localhost:\d+\/editor\/\?reset#[\w-]+/.exec(await mail('somebody asked for a new password'))![0];
      await person.goto(link);
      await person.getByLabel('New password').fill(NEXT);
      await person.getByLabel('Confirm password').fill(NEXT);
      await button(person, 'Reset password').click();
      await button(person, 'Continue to sign in').click();
      await signIn(person, NEXT, code);
      const mails = post.mails.filter((each) => each.includes('somebody asked for a new password')).length;
      await person.goto(`${base}/editor/?tab=Account`);
      const about = await person.getByText('free software under the').innerText();
      await look('about', person);

      // Every session ended with the password, so the owner goes on in this window.
      await person.goto(`${base}/editor/?tab=Team`);
      await button(person, 'Let somebody in').click();
      await person.getByLabel('Name of the person').fill('Rita from support');
      await person.getByLabel('What they come for').fill('The start page looks wrong');
      await look('door', person);
      await button(person, 'Make a link').click();
      const door = await person.getByLabel('Link for support').inputValue();
      await look('door-link', person);
      await button(person, 'Copy link').click();
      await button(person, 'Done').click();

      const helper = await open('', door);
      await helper.getByRole('heading', { name: /^Help with/ }).waitFor();
      await look('support', helper);
      await button(helper, 'Come in').click();
      await helper.locator('.site-nav').waitFor();
      await helper.getByText('You are here to help until').waitFor();
      await look('visit', helper);
      const menu = await helper.locator('.site-nav').getByRole('link').allInnerTexts();
      await helper.goto(`${base}/editor/?page=${home.id}`);
      await helper.locator('.shell iframe').waitFor();
      await look('visit-page', helper);
      const refused = await helper.evaluate(() => fetch('/api/editor/backups').then((res) => res.status));

      await person.reload();
      await button(person, 'What they did').click();
      const did = await person.locator('.visit-log').innerText();
      await look('did', person);
      await button(person, 'End now: access for Rita from support').click();
      await person.getByText('Access ended.').waitFor();
      const ended = await helper.evaluate(() => fetch('/api/editor/pages').then((res) => res.status === 401));

      await person.goto(`${base}/editor/?tab=Site%20settings`);
      await person.getByLabel('Nobody can change anything').check();
      await person.getByLabel('Visitors see a notice instead of the site').check();
      await person.getByRole('textbox', { name: 'Notice' }).fill('Back on Monday.');
      const card = person.locator('form').filter({ hasText: 'Close the site for a while' });
      await button(card, 'Save').click();
      await card.getByText('It applies right away').waitFor();
      await look('switch', person);
      const visitors = (await fetch(base + '/')).status;
      const problem = await call(person, 'PATCH', `/api/editor/pages/${home.id}`, { title: 'Start' }).then(() => '', (e: Error) => e.message);
      await person.reload();
      await person.getByText('Nobody can change anything right now.').waitFor();
      await look('closed', person);
      await person.getByLabel('Nobody can change anything').uncheck();
      await person.getByLabel('Visitors see a notice instead of the site').uncheck();
      await button(card, 'Save').click();
      await card.getByText('It applies right away').waitFor();
      const opened = (await fetch(base + '/')).status;
      await person.goto(`${base}/editor/?tab=Audit%20log`);
      await person.getByLabel('Keep entries').waitFor();
      await look('log', person);
      return { told, mails, about, menu, refused, did, ended, closed: { visitors, refused: problem, opened }, errors };
    }, ['--mail-from', 'server@gesso.test', '--smtp-host', '127.0.0.1', '--smtp-port', String(post.port), '--smtp-plain']);
  } finally {
    for (const context of contexts) await context.close();
    post.close();
  }
}
