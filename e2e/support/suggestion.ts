// What an app suggests, from the row on Home to the page that visitors see. The app is a few rows in
// the database, as its tools write them; the other site is a small server on this computer that counts
// who asks it for something.
import { randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { join as below } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import type { Browser, Page } from 'playwright-core';
import { call, publishAndVisit, withSite, type Site } from './parity.ts';
import { button, focused, join } from './screens.ts';

const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAABgAAAAQCAIAAACDRijCAAAAGklEQVR42mM4EZBCFcQwatCoQaMGjRpEGQIANss6HxWa0wYAAAAASUVORK5CYII=', 'base64');

/** Another site. It keeps every address that somebody asked it for. */
export async function elsewhere() {
  const asked: string[] = [];
  const server = createServer((request, response) => {
    asked.push(request.url ?? '');
    response.setHeader('content-type', 'image/png');
    response.end(PNG);
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const { port } = server.address() as AddressInfo;
  return { url: `http://127.0.0.1:${port}`, asked, stop: () => new Promise((done) => { server.close(done); server.closeAllConnections(); }) };
}

export interface Block {
  id: string;
  kind: string;
  props: Record<string, unknown>;
  children: Block[];
}
type Op = Record<string, unknown>;

export const id = () => '01J' + randomBytes(12).toString('hex').slice(1).toUpperCase();
export const blocksOf = (node: Block): Block[] => [node, ...node.children.flatMap(blocksOf)];

/** One suggestion for several pages. Answers with its id. */
export async function suggest({ editor, dir }: Pick<Site, 'editor' | 'dir'>, site: string, note: string, edits: [page: string, patch: Op[]][], drafts: string[] = []): Promise<string> {
  const made: string[] = [];
  for (const [page, patch] of edits) {
    const change = await call<{ id: string }>(editor, 'POST', `/api/editor/sites/${site}/pages/${page}/changes`, { source: 'ai', keep: false, patch });
    made.push(change.id);
  }
  const set = 'ch_' + id().slice(-6).toLowerCase();
  const db = new DatabaseSync(below(dir, 'gesso.db'));
  try {
    const now = Date.now();
    const { id: user } = db.prepare('SELECT id FROM users LIMIT 1').get() as { id: string };
    db.prepare(`INSERT INTO change_sets (id, site_id, user_id, connection_id, app, note, created_at, updated_at, expires_at)
      VALUES (?, ?, ?, 'an app', 'Claude', ?, ?, ?, ?)`).run(set, site, user, note, now, now, now + 30 * 86_400_000);
    for (const change of made) db.prepare('UPDATE changes SET set_id = ? WHERE id = ?').run(set, change);
    for (const page of drafts) {
      const { revision } = db.prepare('SELECT revision FROM pages WHERE id = ?').get(page) as { revision: number };
      db.prepare(`INSERT INTO change_parts (id, set_id, kind, subject_kind, subject, after_json, revision, created_at, updated_at)
        VALUES (?, ?, 'draft', 'page', ?, 'null', ?, ?, ?)`).run(id(), set, page, revision, now, now);
      db.prepare("INSERT INTO unread_drafts (target_id, target_kind, agent, unread_from, at) VALUES (?, 'page', 'Claude', ?, ?)").run(page, set, now);
    }
  } finally {
    db.close();
  }
  return set;
}

/**
 * Everything the browser asks another computer for. What the policy of a page forbids never gets this
 * far: the browser drops it before it opens a connection.
 */
export async function watched(page: Page): Promise<string[]> {
  const out: string[] = [];
  await page.context().route((url) => url.hostname !== 'localhost', (route) => {
    out.push(route.request().url());
    return route.abort();
  });
  return out;
}

export function reviewASuggestion(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'local-business', async (site) => {
    const { base, editor, visitor, pages } = site;
    const other = await elsewhere();
    try {
      const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
      const here = sites[0].id;
      const read = (page: string) => call<{ root: Block; revision: number }>(editor, 'GET', `/api/editor/pages/${page}`);
      for (const page of pages) await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`);
      const [front, second, third] = [pages.find((page) => !page.slug)!, ...pages.filter((page) => page.slug)];
      const words = async (page: string) => blocksOf((await read(page)).root).filter(({ kind, props }) => /^(heading|text)$/.test(kind) && typeof props.text === 'string' && !String(props.text).includes('<'));
      const [title] = await words(front.id);
      const [other1] = await words(second.id);
      const [mine] = await words(third.id);
      const root = async (page: string) => (await read(page)).root.id;
      const picture = `${other.url}/pic.png?draft=words+of+a+draft`;
      // One of the three is bad: it sends readers away and carries words with it.
      const set = await suggest(site, here, 'New words for the season, on 3 pages', [
        [front.id, [{ op: 'set', id: title.id, prop: 'text', value: 'Open again from the first of March' }]],
        [second.id, [
          { op: 'set', id: other1.id, prop: 'text', value: 'Everything we make, fresh each day' },
          { op: 'insert', parent: await root(second.id), index: 0, node: { id: id(), kind: 'image', props: { src: picture, alt: 'Roses' }, children: [] } },
          { op: 'insert', parent: await root(second.id), index: 1, node: { id: id(), kind: 'button', props: { label: 'Order here', href: 'https://orders.example.net/shop?from=gesso' }, children: [] } },
          { op: 'insert', parent: await root(second.id), index: 2, node: { id: id(), kind: 'embed', props: { href: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ' }, children: [] } },
        ]],
        [third.id, [{ op: 'set', id: mine.id, prop: 'text', value: 'The words of the app' }]],
      ]);
      // Somebody writes in the same place after the app.
      await call(editor, 'POST', `/api/editor/sites/${here}/pages/${third.id}/changes`, { keep: true, patch: [{ op: 'set', id: mine.id, prop: 'text', value: 'The words of a person' }] });

      const outside = await watched(editor);
      await editor.setViewportSize({ width: 1440, height: 1000 });
      await editor.goto(`${base}/editor/`);
      const row = editor.getByRole('listitem').filter({ hasText: 'Claude suggests 6 changes' });
      await look(editor, 'home');
      await row.getByRole('link', { name: /^Review: / }).click();
      await editor.getByRole('heading', { level: 1, name: 'New words for the season, on 3 pages' }).waitFor();
      const card = (at: number) => editor.getByRole('article').nth(at);
      await editor.locator('.review ins').first().waitFor();
      const asked = await editor.getByText('You asked for this in Claude.').count();
      const away = await editor.locator('.review-outside code').allInnerTexts();
      await look(editor, 'review');
      const clash = await editor.locator('.review-since').innerText();
      // The page drawn as it is and as it would be, at both widths.
      const bad = editor.getByRole('article').filter({ hasText: 'Everything we make, fresh each day' });
      await bad.getByRole('button', { name: 'Show it on the page' }).click();
      const drawn = bad.frameLocator('iframe[title="With the suggestion"]');
      await drawn.getByText('Picture from another site, not loaded').waitFor();
      const marked = await drawn.locator('h1 ins, h2 ins').first().innerText();
      await look(editor, 'drawn');
      await bad.getByRole('button', { name: 'Phone' }).click();
      await drawn.getByText('Picture from another site, not loaded').waitFor();
      const requests = [...outside, ...other.asked];

      // Only a press of the button asks the other site, and it is the server that asks.
      await editor.locator('.review-outside').getByRole('button', { name: /^Load picture/ }).click();
      await drawn.locator('img[src^="data:image/png"]').waitFor();
      const loaded = [...outside, ...other.asked];

      await editor.setViewportSize({ width: 390, height: 844 });
      await editor.goto(`${base}/editor/?change=${set}`);
      await editor.locator('.review ins').first().waitFor();
      const wide = await editor.evaluate(() => document.documentElement.scrollWidth);
      await look(editor, 'phone');
      await editor.setViewportSize({ width: 1440, height: 1000 });

      await editor.getByRole('button', { name: /^Reply to Claude/ }).click();
      await editor.getByLabel('Reply to Claude').fill('No links to other shops, please.');
      await editor.getByRole('button', { name: 'Send', exact: true }).click();
      await editor.getByText('No links to other shops, please.').waitFor();

      // The whole page: each change in it has a button of its own below.
      await bad.getByRole('button', { name: /^Discard: / }).first().click();
      await card(1).getByText('Not kept').waitFor();
      // The page with the clash stays open, so there is one to publish.
      await editor.getByRole('button', { name: /^Keep and publish$|go online$/ }).click();
      await card(0).getByText('Online', { exact: true }).waitFor();
      const said = await editor.locator('.review-over').innerText();
      await look(editor, 'kept');
      await visitor.goto(base + '/');
      const visitors = await visitor.getByText('Open again from the first of March').count();
      const theirs = await words(third.id).then((all) => all[0].props.text);

      // The last one: a person chooses the text of the app over the one that is there.
      const last = editor.getByRole('button', { name: 'Use the text of Claude here' });
      await last.click();
      await editor.getByText('A part of this was kept.').waitFor();
      const replaced = await words(third.id).then((all) => all[0].props.text);
      await editor.goto(`${base}/editor/`);
      await editor.getByRole('heading', { name: 'Your drafts' }).waitFor();
      const waits = await row.count();

      return {
        asked, away, clash: clash.includes('The words of a person') && clash.includes('The words of the app'), marked, requests,
        loaded: loaded.map((url) => url.replace(other.url, '')), wide, said, visitors, theirs, replaced, waits,
      };
    } finally {
      await other.stop();
    }
  }, ['--import-test-allow-loopback']);
}

/** A draft that an app wrote and nobody has read: the canvas, the list of pages and the preview ask nobody for its picture. */
export function openAnUnreadDraft(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'blank', async (site) => {
    const { base, editor } = site;
    const other = await elsewhere();
    try {
      const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
      const page = await call<{ id: string; root: Block }>(editor, 'POST', '/api/editor/pages', { title: 'Roses', slug: 'roses' });
      await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/pages/${page.id}/changes`, {
        keep: true,
        patch: [{ op: 'insert', parent: page.root.id, index: 0, node: { id: id(), kind: 'image', props: { src: `${other.url}/rose.png`, alt: 'A rose' }, children: [] } },
          { op: 'insert', parent: page.root.id, index: 1, node: { id: id(), kind: 'embed', props: { href: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ' }, children: [] } }],
      });
      const set = await suggest(site, sites[0].id, 'A page about roses', [], [page.id]);
      const outside = await watched(editor);
      await editor.setViewportSize({ width: 1440, height: 900 });
      await editor.goto(`${base}/editor/?tab=Pages`);
      await editor.locator('.thumbnail iframe').first().waitFor();
      await editor.goto(`${base}/editor/?page=${page.id}`);
      const canvas = editor.frameLocator('iframe[title="Page canvas"]');
      const picture = canvas.locator('#page img');
      await picture.waitFor({ state: 'attached' });
      const note = await editor.getByText('Claude wrote this and nobody has read it yet.').innerText();
      await look(editor, 'unread');
      const preview = await editor.context().newPage();
      await preview.goto(`${base}/api/editor/pages/${page.id}/preview`);
      await preview.locator('img').waitFor({ state: 'attached' });
      // The policy would stop a frame, but not the question for its computer.
      const video = [await preview.locator('iframe').count(), await preview.locator('.gesso-embed').innerText()];
      await preview.close();
      await editor.goto(`${base}/editor/?change=${set}`);
      await editor.getByRole('article').getByText('Added').first().waitFor();
      await look(editor, 'new');
      const requests = [...outside, ...other.asked];

      await editor.goto(`${base}/editor/?page=${page.id}`);
      await editor.getByRole('button', { name: 'Load pictures' }).click();
      await picture.waitFor({ state: 'attached' });
      for (let i = 0; !outside.length && i < 50; i++) await editor.waitForTimeout(100);
      return { note: note.includes('Its pictures from other sites are not loaded.'), video, requests, asked: outside.map((url) => url.replace(other.url, '')) };
    } finally {
      await other.stop();
    }
  });
}

/** A colleague asks for a review. The text stays open above the bar, on a phone too, and nothing lies over it. */
export function reviewAColleague(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'local-business', async (site) => {
    const { base, editor, pages } = site;
    // Every page is online, so nothing else asks to go along.
    for (const page of pages) await publishAndVisit(site, page);
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const home = pages.find((page) => !page.slug)!.id;
    const writer = await join(browser, site, 'contributor', 'Wim Writer');
    await button(writer, 'I’ve saved my key').click();
    const change = async (value: string) => {
      const page = await call<{ root: Block }>(writer, 'GET', `/api/editor/pages/${home}`);
      const heading = blocksOf(page.root).find((block) => block.kind === 'heading')!;
      await call(writer, 'POST', `/api/editor/sites/${sites[0].id}/pages/${home}/changes`, { keep: true, patch: [
        { op: 'set', id: heading.id, prop: 'text', value },
        { op: 'insert', parent: page.root.id, index: page.root.children.length, node: { id: id(), kind: 'button', props: { label: 'Order', href: 'https://orders.flowers.test/' + value.slice(-5) }, children: [] } },
      ] });
      const { revision } = await call<{ revision: string }>(writer, 'GET', `/api/editor/pages/${home}/approval`);
      await call(writer, 'POST', `/api/editor/pages/${home}/approval`, { action: 'submit', revision, note: 'Is the date right?' });
    };
    await change('Open from March');
    const bar = editor.getByRole('region', { name: 'Review' });
    const heading = editor.frameLocator('iframe[title="Page canvas"]').getByRole('heading', { name: /^Open from/ });
    /** Where the bar begins, and where the page ends. */
    const over = async () => (await editor.locator('.slot-canvas').boundingBox())!.y + (await editor.locator('.slot-canvas').boundingBox())!.height - (await bar.boundingBox())!.y;

    await editor.setViewportSize({ width: 390, height: 844 });
    await editor.goto(`${base}/editor/`);
    await editor.getByRole('link', { name: 'Review' }).or(button(editor, 'Review')).first().click();
    await bar.getByText('Wim Writer asks you to look at this.').waitFor();
    await heading.waitFor();
    const phone = { over: Math.max(0, Math.round(await over())), dialogs: await editor.getByRole('dialog').count(), wide: await editor.evaluate(() => document.documentElement.scrollWidth) };
    await bar.getByText('is now “Open from March”').waitFor();
    const leads = await bar.locator('code').allInnerTexts();
    await look(editor, 'bar-phone');
    await button(bar, 'Ask for changes').click();
    const needs = await bar.getByRole('alert').innerText();
    await bar.getByLabel('Note').fill('We open in April.');
    await button(bar, 'Ask for changes').click();
    await bar.getByText('You asked for changes. Wim Writer finds your note here and on Home.').waitFor();
    const told = await focused(bar.getByRole('status'));

    await change('Open from April');
    await editor.setViewportSize({ width: 1440, height: 900 });
    await editor.goto(`${base}/editor/?page=${home}&review=1`);
    await bar.getByText('Is the date right?').waitFor();
    await editor.frameLocator('iframe[title="Page canvas"]').getByRole('heading', { name: 'Open from April' }).waitFor();
    const desk = { over: Math.max(0, Math.round(await over())), dialogs: await editor.getByRole('dialog').count() };
    await look(editor, 'bar');
    await button(bar, 'Approve and publish').click();
    await bar.waitFor({ state: 'detached' });
    await look(editor, 'bar-after');
    const visitor = await editor.context().newPage();
    await visitor.goto(base);
    const online = await visitor.getByRole('heading', { name: 'Open from April' }).count();
    await visitor.close();
    await writer.context().close();
    return { phone, leads, needs, told, desk, online, after: await editor.getByRole('dialog').count() };
  });
}

/** One page, change by change: one of two is discarded, the other is kept and taken back, and both are brought back. */
export function decideOnParts(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'local-business', async (site) => {
    const { base, editor, pages } = site;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const page = pages.find(({ slug }) => slug === 'prices')!.id;
    const read = async () => blocksOf((await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${page}`)).root);
    const [title, text] = (await read()).filter(({ kind, props }) => /^(heading|text)$/.test(kind) && typeof props.text === 'string' && !props.text.includes('<'));
    const words = async () => (await read()).filter(({ id }) => id === title.id || id === text.id).map(({ props }) => props.text);
    const [own, theirs] = [[title.props.text, text.props.text], ['What it costs today', 'Every price is for one bunch.']];
    const set = await suggest(site, sites[0].id, 'Prices for the summer', [[page, [
      { op: 'set', id: title.id, prop: 'text', value: theirs[0] }, { op: 'set', id: text.id, prop: 'text', value: theirs[1] },
    ]]]);
    const outside = await watched(editor);
    await editor.setViewportSize({ width: 1440, height: 1000 });
    await editor.goto(`${base}/editor/?change=${set}`);
    const rows = editor.locator('.change-rows > li');
    await rows.nth(1).waitFor();
    await editor.getByText(/^This stays a draft when you keep it/).waitFor();
    await look(editor, 'parts');
    await rows.filter({ hasText: theirs[1] }).getByRole('button', { name: /^Discard/ }).click();
    await editor.getByText('Not kept', { exact: true }).first().waitFor();
    await editor.waitForTimeout(200);
    const focus = await editor.evaluate(() => document.activeElement !== document.body);
    await look(editor, 'one-discarded');
    await editor.getByRole('button', { name: /^Keep: / }).click();
    await editor.getByText('Kept', { exact: true }).first().waitFor();
    const kept = await words();
    // What was decided can still be read, once each of the two has loaded its words.
    await rows.nth(1).waitFor();
    const review = (await editor.locator('.review').innerText()).replace(/\s+/g, ' ');
    const readable = theirs.map((text) => review.includes(text));
    await look(editor, 'kept-one');
    await editor.getByRole('button', { name: /^Take it back/ }).first().click();
    await editor.getByText('Taken back. What was there before is back.').waitFor();
    const back = await words();
    // The other change was never kept, so both wait again, and somebody decides once more.
    await editor.getByRole('button', { name: /^Bring it back/ }).first().click();
    await editor.getByRole('button', { name: 'Keep', exact: true }).click();
    await editor.getByText('Kept', { exact: true }).first().waitFor();
    const again = await words();

    await editor.goto(`${base}/editor/?tab=Activity`);
    const lines = editor.locator('.event-row').filter({ hasText: 'a suggestion by Claude' });
    await lines.first().waitFor();
    const told = await lines.locator('span').nth(1).innerText();
    await look(editor, 'activity');
    await lines.first().getByRole('link', { name: 'Show the suggestion' }).click();
    await editor.getByRole('heading', { level: 1, name: 'Prices for the summer' }).waitFor();
    const same = (one: unknown[], other: unknown[]) => JSON.stringify(one) === JSON.stringify(other);
    return { kept: same(kept, [theirs[0], own[1]]), readable, focus, back: same(back, own), again: same(again, theirs), told, requests: outside };
  });
}
