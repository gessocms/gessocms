#!/usr/bin/env node
// Makes the example sites that the website shows. Each one is a starter of Gesso with its own words and
// pictures: this script starts a gesso, makes the site, publishes all of it, and keeps the files that it
// wrote, and a picture of the first page. It contacts nothing but this computer.
//
//   (cd editor && npm ci && npm run build) && cargo build -p gesso
//   (cd e2e && npm ci)
//   node website/scripts/examples.mjs
//
// The sites stand in folders of one website here, while Gesso writes each for an address of its own. So
// this changes three things in them: addresses get the folder in front, styles go into a file, because the
// website allows none inside a page, and only the WebP pictures are kept. A line on top says what it is,
// and forms cannot be sent.
//
// GESSO=/path/to/gesso   another program than target/debug/gesso
// CHROMIUM=/path/to/one  another browser than the one of e2e/
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { call, withServer } from '../../e2e/support/parity.ts';
import { both, presser } from './press.mjs';

const at = (path) => fileURLToPath(new URL(`../../${path}`, import.meta.url));
const { chromium } = createRequire(at('e2e/package.json'))('playwright-core');
const OUT = at('website/examples/');
const EXAMPLES = JSON.parse(readFileSync(at('website/data/examples.json'), 'utf8'));

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const press = await presser(browser);
const files = (dir) => readdirSync(dir, { withFileTypes: true, recursive: true }).filter((one) => one.isFile()).map((one) => join(one.parentPath, one.name));

/** One page of a finished site, for the folder `/examples/<id>`. */
function settle(html, id, name, styles, single) {
  const base = `/examples/${id}`;
  const own = (path) => (path === '/' ? `${base}/` : base + path + (/\.\w+$|\/$/.test(path) ? '' : '/'));
  const link = (address) => {
    const [, path, end] = /^([^?#]*)(.*)$/.exec(address);
    return path.startsWith('/') && !path.startsWith('//') ? own(path) + end : address;
  };
  const out = html
    // For search engines, which are asked to leave these sites out.
    .replace(/<script type="application\/ld\+json">[^]*?<\/script>|<link rel="(?:canonical|alternate)"[^>]*>/g, '')
    .replace(/(<[^>]*)\sstyle="([^"]*)"/g, (all, before, text) => {
      if (!single.includes(text)) single.push(text);
      return `${before} data-style="${single.indexOf(text) + 1}"`;
    })
    // The picture itself is then the WebP one, in the sizes that its source names.
    .replace(/<source\b[^>]*type="image\/webp"[^>]*srcset="([^"]*)"[^>]*>|<source\b[^>]*srcset="([^"]*)"[^>]*type="image\/webp"[^>]*>/g, '')
    .replace(/(\/media\/[0-9a-f]{64}(?:-\d+)?)\.(?:jpe?g|png)/g, '$1.webp')
    .replace(/\s(href|src|poster)="([^"]*)"/g, (all, key, address) => ` ${key}="${link(address)}"`)
    .replace(/\ssrcset="([^"]*)"/g, (all, list) => ` srcset="${list.split(',').map((one) => one.trim().split(' ')).map(([address, size]) => [link(address), size].join(' ')).join(', ')}"`)
    .replace(/(<form\b[^>]*?)\saction="[^"]*"/g, '$1')
    .replace(/<button\b(?=[^>]*type="submit")/g, '<button disabled')
    .replace(/<style>([^]*?)<\/style>/g, (all, text) => {
      if (!styles.includes(text)) styles.push(text);
      return `<link rel="stylesheet" href="${base}/style-${styles.indexOf(text) + 1}.css">`;
    })
    .replace(/<body([^>]*)>/, `<body$1><p class="gesso-example">An example made with Gesso, from its starter “${name}”. Names and prices are made up. <a href="/#examples">All examples</a></p>`)
    .replace('</head>', `${single.length ? `<link rel="stylesheet" href="${base}/single.css">` : ''}<link rel="stylesheet" href="/examples/example.css"></head>`);
  const [refused] = /<style|<[^>]*\sstyle="[^"]*"|<script[^>]*>|\son\w+="[^"]*"/.exec(out) ?? [];
  if (refused) throw new Error(`${id}: the website does not allow ${refused.slice(-200)}`);
  return out;
}

try {
  rmSync(OUT, { recursive: true, force: true });
  mkdirSync(OUT, { recursive: true });
  cpSync(at('website/src/example.css'), `${OUT}example.css`);
  for (const { id, title } of EXAMPLES) {
    const { name } = JSON.parse(readFileSync(at(`templates/${id}.json`), 'utf8'));
    await withServer(process.env.GESSO ?? at('target/debug/gesso'), async (base, dir) => {
      const context = await browser.newContext();
      const editor = await context.newPage();
      await editor.goto(`${base}/editor/`);
      await call(editor, 'POST', '/api/auth/setup', { name: 'Rosa', email: 'rosa@rosaflowers.example', password: 'e2e-owner-password' });
      await call(editor, 'POST', '/api/editor/pages', { title, slug: '', starter: id });
      const { sites: [site] } = await call(editor, 'GET', '/api/editor/sites');
      const { pages } = await call(editor, 'GET', '/api/editor/pages');
      const { collections } = await call(editor, 'GET', `/api/editor/sites/${site.id}/collections`);
      const online = async (path) => call(editor, 'POST', `/api/editor/${path}/publish`, {});
      for (const page of pages) await online(`pages/${page.id}`);
      for (const { id: list } of collections) {
        const { items } = await call(editor, 'GET', `/api/editor/collections/${list}/items`);
        for (const item of items) await online(`items/${item.id}`);
      }
      const from = join(dir, 'public'), styles = [], single = [], used = new Set();
      for (const file of files(from).filter((file) => file.endsWith('.html') && !file.endsWith('404.html'))) {
        const to = OUT + id + file.slice(from.length);
        const html = settle(readFileSync(file, 'utf8'), id, name, styles, single);
        for (const [, picture] of html.matchAll(/\/media\/([\w-]+\.\w+)/g)) used.add(picture);
        mkdirSync(dirname(to), { recursive: true });
        writeFileSync(to, html);
      }
      styles.forEach((text, i) => writeFileSync(`${OUT}${id}/style-${i + 1}.css`, `${text}\n`));
      // As strong as they were in the page.
      if (single.length) writeFileSync(`${OUT}${id}/single.css`, single.map((text, i) => `[data-style="${i + 1}"]{${text.replaceAll('&quot;', '"').split(';').filter((one) => one.trim()).map((one) => `${one}!important`).join(';')}}\n`).join(''));
      if (used.size) mkdirSync(`${OUT}${id}/media`, { recursive: true });
      for (const picture of used) {
        if (!existsSync(`${from}/media/${picture}`)) throw new Error(`${id}: no picture ${picture}`);
        cpSync(`${from}/media/${picture}`, `${OUT}${id}/media/${picture}`);
      }
      // The home page as a phone shows it, so that its words can still be read in a card.
      const visitor = await browser.newPage({ viewport: { width: 390, height: 455 }, deviceScaleFactor: 2, reducedMotion: 'reduce' });
      await visitor.route((to) => to.hostname !== 'localhost', (route) => route.abort());
      await visitor.goto(`${base}/`, { waitUntil: 'networkidle' });
      for (const [i, { bytes }] of (await press(await visitor.screenshot(), 0.8, both)).entries()) writeFileSync(at(`website/pictures/example-${id}${i ? '-small' : ''}.webp`), bytes);
      await visitor.close();
      await context.close();
      const all = files(OUT + id);
      console.log(`${id}: ${all.filter((file) => file.endsWith('.html')).length} pages, ${used.size} pictures, ${styles.length} styles, ${Math.round(all.reduce((sum, file) => sum + readFileSync(file).length, 0) / 1024)} KB`);
    });
  }
} finally {
  await browser.close();
}
