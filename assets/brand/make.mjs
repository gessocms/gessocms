#!/usr/bin/env node
// Writes every logo file of this repository from mark.mjs, so that they cannot differ.
//
//   node assets/brand/make.mjs           write them all (needs the browser of e2e/, or CHROMIUM=/path/to/one)
//   node assets/brand/make.mjs --check   say which are not what mark.mjs makes now (needs nothing)
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { still } from '../../editor/src/auth/brushShape.ts';
import { avatar, icon, INK, PAPER, SIGNAL, wordmark } from './mark.mjs';

const at = (path) => fileURLToPath(new URL(`../../${path}`, import.meta.url));
const hash = (data) => createHash('sha256').update(data).digest('hex').slice(0, 16);

const FONT = 'docs-site/static/geist.woff2';
/** The picture that chats and social networks show beside a link. */
const social = () => `<style>
  @font-face { font-family: Geist; src: url(data:font/woff2;base64,${readFileSync(at(FONT), 'base64')}); font-weight: 100 900; }
  body { margin: 0; width: 1200px; height: 630px; overflow: hidden; background: ${PAPER}; color: ${INK}; position: relative; }
  h1 { position: absolute; left: 72px; top: 64px; margin: 0; font: 600 96px/1 Geist; letter-spacing: -.055em; }
  .name { position: absolute; left: 72px; bottom: 58px; width: 190px; }
  .brush { position: absolute; left: 452px; top: 100px; width: 735px; }
  .name svg, .brush svg { display: block; width: 100%; height: auto; }
</style><h1>Built for<br>speed.<br>Designed<br>for scale.</h1><div class="name">${wordmark()}</div><div class="brush">${still()}</div>`;

/** What is text, and where it lies. */
const TEXT = {
  'assets/brand/icon.svg': icon(),
  'assets/brand/wordmark.svg': wordmark(),
  'assets/brand/wordmark-dark.svg': wordmark('#fff'),
  'assets/brand/avatar-light.svg': avatar(false),
  'assets/brand/avatar-dark.svg': avatar(true),
  'editor/public/icon.svg': icon(),
  'docs-site/static/favicon.svg': icon(),
  'docs-site/static/wordmark.svg': wordmark(),
  'docs-site/static/wordmark-dark.svg': wordmark('#fff'),
};
/** Draw the dot in their own styles, and have to use its color. */
const OWN = ['crates/gesso-server/build.rs', 'docs-site/static/style.css', 'editor/src/auth/brushShape.ts', 'editor/src/tokens.css', 'website/src/style.css'];
const page = (svg) => `<style>body{margin:0;background:none}svg{display:block;width:100vw;height:100vh}</style>${svg}`;
/** What a browser draws: the page, its size, and where it lies. A list of sizes becomes one .ico. */
const DRAWN = [
  [page(icon()), [512, 512], ['assets/brand/icon-512.png']],
  [page(icon()), [16, 32, 48], ['assets/brand/favicon.ico', 'docs-site/static/favicon.ico']],
  // iOS rounds the corners itself.
  [page(icon().replace(/ rx="\d+"/, '')), [180, 180], ['assets/brand/apple-touch-icon.png']],
  [page(avatar(false)), [800, 800], ['assets/brand/avatar-light.png']],
  [page(avatar(true)), [800, 800], ['assets/brand/avatar-dark.png']],
  [social(), [1200, 630], ['assets/brand/og.png', 'docs-site/static/og.png']],
];
/** Remembers from which page each picture was drawn: two browsers do not draw the same bytes. */
const DRAWN_FROM = 'assets/brand/drawn.json';

/** An .ico that holds PNG files, as every browser since 2010 reads it. */
function ico(sizes, pngs) {
  const head = Buffer.alloc(6 + 16 * pngs.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(pngs.length, 4);
  let offset = head.length;
  pngs.forEach((png, i) => {
    const entry = 6 + 16 * i;
    head.writeUInt8(sizes[i], entry);
    head.writeUInt8(sizes[i], entry + 1);
    head.writeUInt16LE(1, entry + 4);
    head.writeUInt16LE(32, entry + 6);
    head.writeUInt32LE(png.length, entry + 8);
    head.writeUInt32LE(offset, entry + 12);
    offset += png.length;
  });
  return Buffer.concat([head, ...pngs]);
}

if (process.argv.includes('--check')) {
  const from = JSON.parse(readFileSync(at(DRAWN_FROM), 'utf8'));
  const wrong = Object.entries(TEXT).filter(([path, text]) => !existsSync(at(path)) || readFileSync(at(path), 'utf8') !== text).map(([path]) => path);
  for (const [html, , paths] of DRAWN) {
    for (const path of paths) {
      const was = from[path];
      if (!existsSync(at(path)) || was?.page !== hash(html) || was.file !== hash(readFileSync(at(path)))) wrong.push(path);
    }
  }
  const other = OWN.filter((path) => !readFileSync(at(path), 'utf8').includes(SIGNAL));
  if (other.length) {
    console.error(`These draw a dot that is not ${SIGNAL}:\n  ${other.join('\n  ')}`);
    process.exitCode = 1;
  }
  if (wrong.length) {
    console.error(`Not what assets/brand/mark.mjs makes:\n  ${wrong.join('\n  ')}\nRun node assets/brand/make.mjs`);
    process.exit(1);
  }
  console.log(`${Object.keys(TEXT).length + Object.keys(from).length} brand files come from one source`);
} else {
  const { chromium } = createRequire(at('e2e/package.json'))('playwright-core');
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
  const shot = async (html, width, height) => {
    const tab = await browser.newPage({ viewport: { width, height } });
    await tab.setContent(html);
    await tab.evaluate(() => Promise.all([...document.fonts].map((font) => font.load())));
    const png = await tab.screenshot({ omitBackground: true });
    await tab.close();
    return png;
  };
  const from = {};
  for (const [html, size, paths] of DRAWN) {
    const file = paths[0].endsWith('.ico')
      ? ico(size, await Promise.all(size.map((px) => shot(html, px, px))))
      : await shot(html, ...size);
    for (const path of paths) {
      writeFileSync(at(path), file);
      from[path] = { page: hash(html), file: hash(file) };
    }
  }
  await browser.close();
  for (const [path, text] of Object.entries(TEXT)) writeFileSync(at(path), text);
  writeFileSync(at(DRAWN_FROM), JSON.stringify(from, null, 2) + '\n');
  console.log(`wrote ${Object.keys(TEXT).length + Object.keys(from).length} files, all with ${SIGNAL}`);
}
