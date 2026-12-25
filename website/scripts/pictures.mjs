#!/usr/bin/env node
// Takes the pictures of the app that the website and the README show. Nothing in them is drawn:
// it starts a gesso of its own, makes the site of a flower shop, works in it like a person, and
// photographs what is on the screen. Run it again whenever the editor looks different.
//
//   (cd editor && npm ci && npm run build) && cargo build -p gesso-server
//   (cd e2e && npm ci)
//   node website/scripts/pictures.mjs [name ...]     all pictures, or those that are named
//
// GESSO=/path/to/gesso   another program than target/debug/gesso
// CHROMIUM=/path/to/one  another browser than the one of e2e/
import { mkdirSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { all, blockAt, openEditor, saved, treeOf, wordsOf } from '../../e2e/support/hands.ts';
import { call, withServer } from '../../e2e/support/parity.ts';
import { send } from '../../e2e/support/samples.ts';
import { button, join } from '../../e2e/support/screens.ts';

const at = (path) => fileURLToPath(new URL(`../../${path}`, import.meta.url));
const { chromium } = createRequire(at('e2e/package.json'))('playwright-core');
const OUT = at('website/pictures/');
const BIN = process.env.GESSO ?? at('target/debug/gesso');
const DESK = { width: 1360, height: 850 }, PHONE = { width: 390, height: 844 }, TABLET = { width: 800, height: 900 };
/** The shop. Nobody has this telephone number: it is from the range for films. */
const FACTS = [['0555 0100', '020 7946 0321'], ['12 Garden Street', '12 Garden Street, Hove'], ['€14', '€12'],
  ['For the kitchen table, for weddings and for saying goodbye.', 'Ten roses for €12, tied while you wait.']];
const only = process.argv.slice(2);

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
/** One tab that turns what was photographed into WebP, so that no other program is needed for it. */
const press = await browser.newPage();

/** Keeps a picture in its full size, and for a wide one also in half of it. */
async function keep(name, png, quality = 0.86) {
  const files = await press.evaluate(async ([data, quality]) => {
    const picture = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const out = [];
    for (const width of [picture.width, Math.round(picture.width / 2)]) {
      const small = await createImageBitmap(picture, { resizeWidth: width, resizeQuality: 'high' });
      const canvas = new OffscreenCanvas(small.width, small.height);
      canvas.getContext('2d').drawImage(small, 0, 0);
      const bytes = new Uint8Array(await (await canvas.convertToBlob({ type: 'image/webp', quality })).arrayBuffer());
      let text = '';
      for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
      out.push({ width: small.width, height: small.height, data: btoa(text) });
    }
    return out;
  }, [png.toString('base64'), quality]);
  mkdirSync(OUT, { recursive: true });
  files.forEach(({ data }, i) => writeFileSync(`${OUT}${name}${i ? '-small' : ''}.webp`, Buffer.from(data, 'base64')));
  console.log(`${name}: ${files.map((f) => `${f.width} x ${f.height}, ${Math.round((f.data.length * 0.75) / 1024)} KB`).join('; ')}`);
}

/** The same work in the light and in the dark look of the editor. */
async function looks(name, state, viewport, work, more = {}) {
  if (only.length && !only.includes(name)) return;
  for (const look of ['light', 'dark']) {
    const context = await browser.newContext({
      viewport, deviceScaleFactor: 2, colorScheme: look, storageState: state, reducedMotion: 'reduce', locale: 'en-GB', timezoneId: 'Europe/London', ...more,
    });
    await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
    const page = await context.newPage();
    try {
      const png = await work(page);
      if (png) await keep(`${name}-${look}`, png);
    } finally {
      await context.close();
    }
  }
}
const phone = { hasTouch: true, isMobile: true };

try {
  await withServer(BIN, async (base) => {
    const inside = await browser.newContext({ viewport: DESK });
    const editor = await inside.newPage();
    await editor.goto(`${base}/editor/`);
    await call(editor, 'POST', '/api/auth/setup', { name: 'Rosa', email: 'rosa@rosaflowers.example', password: 'e2e-owner-password' });
    await call(editor, 'POST', '/api/editor/pages', { title: 'Rosa Flowers', slug: '', starter: 'local-business' });
    const { sites } = await call(editor, 'GET', '/api/editor/sites');
    const { pages } = await call(editor, 'GET', '/api/editor/pages');
    const prices = pages.find(({ slug }) => slug === 'prices').id;
    const read = async (id) => all((await call(editor, 'GET', `/api/editor/pages/${id}`)).root);
    /** One edit as the editor sends it, by whoever is signed in there. */
    const change = (who, id, patch) => call(who, 'POST', `/api/editor/sites/${sites[0].id}/pages/${id}/changes`, { keep: true, patch });
    for (const { id } of pages) {
      const patch = [];
      for (const block of await read(id)) {
        for (const prop of ['text', 'label']) {
          for (const [was, own] of FACTS) {
            if (block.props[prop]?.includes?.(was)) patch.push({ op: 'set', id: block.id, prop, value: block.props[prop].replace(was, own) });
          }
        }
        // Lower on a phone, so that the heading and the price are on one screen.
        if (block.kind === 'image' && id === prices) patch.push({ op: 'set_style', id: block.id, prop: 'mobile:aspect-ratio', value: '16 / 9' });
        if (block.props.href?.startsWith('tel:')) patch.push({ op: 'set', id: block.id, prop: 'href', value: 'tel:02079460321' });
      }
      if (patch.length) await change(editor, id, patch);
      await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
    }
    const ana = await join(browser, { base, editor }, 'editor', 'Ana');
    await button(ana, 'I’ve saved my key').click();
    const state = await inside.storageState();

    /** Rosa clicks a price and types another. Visitors have the old one until the end. */
    const roses = (await read(prices)).find((block) => wordsOf(block) === '€12').id;
    const typing = async (page) => {
      await openEditor(page, base, prices, '#edit');
      await blockAt(page, roses).click();
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type('€15');
      await saved(page);
      await page.waitForTimeout(600);
    };
    await looks('edit', state, DESK, async (page) => {
      await typing(page);
      return page.screenshot();
    });
    await looks('phone', state, PHONE, async (page) => {
      await typing(page);
      return page.screenshot();
    }, phone);

    await looks('tablet', state, TABLET, async (page) => {
      await typing(page);
      return page.screenshot();
    }, phone);

    // For the top of the website on a phone: as low as it can be with the heading and the price.
    await looks('phone-top', state, { width: 390, height: 748 }, async (page) => {
      await typing(page);
      return page.screenshot();
    }, phone);

    // A new page. Ana has added a line to it, and its picture has no description yet.
    const { id: weddings } = await call(editor, 'POST', '/api/editor/pages', { title: 'Weddings', slug: 'weddings' });
    const { root } = await call(editor, 'GET', `/api/editor/pages/${weddings}`);
    const drawing = (await read(prices)).filter((block) => block.kind === 'image').at(-1).props.src;
    await press.setContent(`<style>body{margin:0}img{display:block;width:100vw}</style><img src="data:image/webp;base64,${
      Buffer.from(await (await fetch(base + drawing)).arrayBuffer()).toString('base64')}">`);
    const { src: bouquet } = await send(editor, { name: 'bouquet.png', mimeType: 'image/png', buffer: await press.locator('img').screenshot() });
    const made = (n, kind, props, style = {}, children = []) => ({ id: `01J${String(n).padStart(23, '0')}`, kind, props, style, children });
    await change(editor, weddings, [...root.children.map(({ id }) => ({ op: 'remove', id })), {
      op: 'insert', parent: root.id, index: 0, node: made(1, 'section', {}, {
        padding: 'var(--site-space-xxl) var(--site-gutter)', display: 'grid', gap: 'var(--site-space-xl)', 'align-items': 'center',
        'grid-template-columns': 'minmax(0, 1fr) minmax(0, 1fr)', 'mobile:grid-template-columns': 'minmax(0, 1fr)',
      }, [
        made(2, 'container', {}, { display: 'flex', 'flex-direction': 'column', gap: 'var(--site-space-m)' }, [
          made(3, 'heading', { level: 1, text: 'Flowers for your wedding', look: 'title' }, { margin: '0' }),
          made(4, 'text', { text: 'Tell us the date and the colours. We make a drawing for you first.', look: 'lead' }, { margin: '0' }),
        ]),
        made(5, 'image', { src: bouquet }, { width: '100%', 'border-radius': 'var(--site-radius-l)' }),
      ]),
    }]);
    const words = (await read(weddings)).find((block) => wordsOf(block).startsWith('Tell us')).id;
    await change(ana, weddings, [{ op: 'set', id: words, prop: 'text', value: 'Tell us the date and the colours. We make a drawing for you first, free of charge.' }]);
    const { revision, metadata } = await call(editor, 'GET', `/api/editor/pages/${weddings}/seo`);
    await call(editor, 'PUT', `/api/editor/pages/${weddings}/seo`, { revision, metadata: { ...metadata, description: 'Flowers for your wedding, made in our shop in Hove.' } });
    for (const [name, size, more] of [['publish', { width: 1360, height: 1000 }], ['phone-publish', { width: 360, height: 800 }, phone]]) {
      await looks(name, state, size, async (page) => {
        await openEditor(page, base, weddings, '#edit');
        await button(page.locator('.topbar'), 'Publish').click();
        const panel = page.getByRole('dialog');
        await panel.waitFor();
        await panel.getByText('Describe the picture').waitFor();
        await page.waitForTimeout(600);
        return panel.screenshot();
      }, more);
    }

    // What an AI app suggests. A version whose apps can only look has no such screen, and gets no picture of it.
    if (only.length && !only.some((name) => name.endsWith('review'))) return;
    await change(editor, prices, [{ op: 'set', id: roses, prop: 'text', value: '€12' }]);
    await call(editor, 'POST', `/api/editor/pages/${prices}/publish`, {});
    const app = await call(editor, 'POST', '/api/editor/connect/keys', { name: 'Claude', level: 'suggest', days: 30 }).catch(() => null);
    if (!app) return console.log('review: left out, AI apps cannot suggest anything in this version');
    const ask = async (name, args) => {
      const answer = await fetch(`${base}/mcp`, {
        method: 'POST',
        headers: { authorization: `Bearer ${app.key}`, 'content-type': 'application/json', accept: 'application/json, text/event-stream' },
        body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }),
      }).then((r) => r.json());
      const text = answer.result?.content?.[0]?.text;
      if (!text || answer.result.isError) throw new Error(`${name}: ${JSON.stringify(answer)}`);
      return text;
    };
    const found = await ask('find_content', { text: '€12' });
    const edits = found.split('\n').flatMap((line) => /^\S+#\S+/.exec(line) ?? []).map((where) => ({ at: where, do: 'replace_text', find: '€12', with: '€15' }));
    const suggested = await ask('edit_content', { edits, note: 'Roses from €12 to €15, on 2 pages' });
    const id = /ch_\w+/.exec(suggested)[0];
    for (const [name, size, more] of [['review', { width: 1160, height: 900 }], ['tablet-review', TABLET, phone], ['phone-review', PHONE, phone]]) {
      await looks(name, state, size, async (page) => {
        await page.goto(`${base}/editor/?change=${id}`);
        await page.locator('ins').first().waitFor();
        await page.waitForTimeout(600);
        return page.screenshot();
      }, more);
    }
  });
} finally {
  await browser.close();
}
