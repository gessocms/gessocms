#!/usr/bin/env node
// Opens pages of the finished docs in a browser, on a phone and on a desk, by day and by night, and says
// what is wrong. Uses the browser and axe of e2e/ (cd e2e && npm ci). It contacts nothing but this computer.
//
//   cd docs-site
//   zola build --base-url http://localhost:5098 --output-dir ../target/docs-look --force
//   node scripts/look.mjs ../target/docs-look 5098 [folder for screenshots]
//
// CHROMIUM=/path/to/one takes another browser.
import { existsSync, mkdirSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { inspect } from '../../e2e/support/axe.ts';

const { chromium } = createRequire(fileURLToPath(new URL('../../e2e/package.json', import.meta.url)))('playwright-core');
const [folder, port, shots] = process.argv.slice(2);
if (!folder || !port) throw new Error('node scripts/look.mjs <folder of zola build> <port of its --base-url> [folder for screenshots]');
if (shots) mkdirSync(shots, { recursive: true });
/** The start, a page with a picture, two with commands and tables, one with the longest table, and the list of everything. */
const PATHS = ['/', '/write/swap-a-picture/', '/run/internet/', '/run/strapi/', '/run/settings/', '/topics/'];
const TYPES = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.mjs': 'text/javascript', '.json': 'application/json', '.svg': 'image/svg+xml', '.webp': 'image/webp', '.woff2': 'font/woff2' };
const problems = [];
const check = (right, what) => { if (!right) problems.push(what); };

const server = createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, 'http://localhost').pathname));
  const file = join(folder, path.endsWith('/') ? `${path}index.html` : path);
  if (!existsSync(file) || !statSync(file).isFile()) return void response.writeHead(404).end();
  response.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
}).listen(Number(port), '127.0.0.1');
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const width of [390, 1360]) for (const colorScheme of ['light', 'dark']) {
    const context = await browser.newContext({ viewport: { width, height: 900 }, colorScheme, reducedMotion: 'reduce' });
    await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
    const page = await context.newPage();
    page.on('pageerror', (error) => problems.push(`${error}`));
    for (const path of PATHS) {
      const where = `${path} ${width} ${colorScheme}`;
      check((await page.goto(`http://localhost:${port}${path}`)).ok(), `${where}: is not there`);
      await page.waitForTimeout(200);
      check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: scrolls sideways`);
      for (const found of await inspect(page, { headings: true })) problems.push(`${where}: ${typeof found === 'string' ? found : JSON.stringify(found)}`);
      // The keyboard gets to what is wider than its place, hears its name, and scrolls it.
      for (const box of await page.locator('.code pre, .table-scroll').all()) {
        const [wide, stops, name] = await box.evaluate((el) => [el.scrollWidth > el.clientWidth, el.tabIndex === 0, el.getAttribute('aria-label')]);
        check(wide === stops && wide === Boolean(name), `${where}: a box that ${wide ? 'scrolls cannot be reached' : 'does not scroll stops the keyboard'}`);
        if (!wide || !stops) continue;
        await box.focus();
        await page.keyboard.press('ArrowRight');
        await page.waitForTimeout(150);
        check(await box.evaluate((el) => el.scrollLeft > 0), `${where}: the arrow keys do not scroll a box`);
      }
      for (const link of await page.locator('figure a').all()) {
        await link.locator('img').evaluate((image) => { image.loading = 'eager'; return image.decode(); });
        const [shown, scale, leads] = await link.evaluate((el) => {
          const image = el.querySelector('img'), used = [...el.querySelectorAll('source')].find((one) => matchMedia(one.media).matches) ?? image;
          // The files have more dots than the window had: 1.3 for all of it, 2 for the part on a phone.
          return [image.currentSrc, image.getBoundingClientRect().width / (used.getAttribute('width') / (/-phone-(light|dark)\.webp$/.test(image.currentSrc) ? 2 : 1.3)), el.href];
        });
        check(scale > 0.55, `${where}: ${shown.split('/').at(-1)} at ${Math.round(scale * 100)} % cannot be read`);
        for (const one of [shown, leads]) check(one.endsWith(`-${colorScheme}.webp`), `${where}: shows or opens ${one.split('/').at(-1)}`);
        check(!leads.includes('-phone-') || leads.includes('build-phone-'), `${where}: opens a part and not the whole window`);
      }
      if (shots) await page.screenshot({ path: `${shots}/${path.replaceAll('/', '-').slice(1) || 'start-'}${width}-${colorScheme}.png` });
    }
    await context.close();
  }
} finally {
  await browser.close();
  server.close();
}
console.log([...new Set(problems), `docs: ${PATHS.length} pages at two widths, light and dark, ${problems.length} problems`].join('\n'));
if (problems.length) process.exitCode = 1;
