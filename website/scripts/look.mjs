#!/usr/bin/env node
// Opens the finished website in a browser, at every size and in both looks, and says what is wrong.
// Uses the browser and axe of e2e/ (cd e2e && npm ci). CHROMIUM=/path/to/one takes another browser.
//
//   node website/scripts/build.mjs && node website/scripts/look.mjs [folder for screenshots]
import { mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { inspect } from '../../e2e/support/axe.ts';
import { serve } from './serve.mjs';

const { chromium } = createRequire(fileURLToPath(new URL('../../e2e/package.json', import.meta.url)))('playwright-core');
const shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });
const WIDTHS = [320, 390, 640, 768, 861, 1024, 1360, 1920];
const problems = [];
const check = (right, what) => { if (!right) problems.push(what); };

const server = await serve();
const base = `http://localhost:${server.address().port}`;
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });

async function open(options, use, path = '/') {
  const context = await browser.newContext({ permissions: ['clipboard-read', 'clipboard-write'], ...options });
  const page = await context.newPage();
  page.on('pageerror', (error) => problems.push(`${path}: ${error}`));
  page.on('console', (message) => message.type() === 'error' && !message.text().includes('404') && problems.push(`${path}: ${message.text()}`));
  page.on('request', (request) => check(request.url().startsWith(base), `asked another host: ${request.url()}`));
  try {
    await page.goto(base + path);
    return await use(page);
  } finally {
    await context.close();
  }
}
const canvases = (page) => page.locator('.brush canvas').count();
/** How many frames the brush draws in half a second. */
const frames = (page) => page.evaluate(() => new Promise((done) => {
  let drawn = 0;
  const { prototype } = CanvasRenderingContext2D, clear = prototype.clearRect;
  prototype.clearRect = function (...box) { drawn++; return clear.apply(this, box); };
  setTimeout(() => { prototype.clearRect = clear; done(drawn); }, 500);
}));

try {
  for (const width of WIDTHS) {
    for (const colorScheme of ['light', 'dark']) {
      for (const path of ['/', '/nothing']) {
        const where = `${path} ${width} ${colorScheme}`;
        await open({ viewport: { width, height: 900 }, colorScheme, reducedMotion: 'reduce' }, async (page) => {
          // Pictures further down load when they are near.
          const pictures = await page.evaluate(async () => {
            for (const image of document.images) image.loading = 'eager';
            return (await Promise.all([...document.images].map((image) => image.decode().then(() => '', () => image.currentSrc)))).filter(Boolean);
          });
          check(!pictures.length, `${where}: no picture at ${pictures}`);
          check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: scrolls sideways`);
          for (const found of await inspect(page, { headings: true })) problems.push(`${where}: ${typeof found === 'string' ? found : JSON.stringify(found)}`);
          if (shots) await page.screenshot({ path: `${shots}/${path === '/' ? 'home' : 'missing'}-${width}-${colorScheme}.png`, fullPage: true });
        }, path);
      }
    }
  }

  await open({ viewport: { width: 1360, height: 900 } }, async (page) => {
    await page.locator('.brush.live canvas').waitFor();
    await page.waitForTimeout(3500);
    check(await frames(page) === 0, 'the brush draws although nothing moves');
    const box = await page.locator('.brush').boundingBox();
    await page.mouse.move(box.x + 100, box.y + 100);
    check(await frames(page) > 0, 'the brush does not follow the pointer');
    const copy = page.getByRole('button', { name: 'Copy' });
    await copy.click();
    await page.getByRole('button', { name: 'Copied' }).waitFor();
    check(await page.evaluate(() => navigator.clipboard.readText()) === await page.locator('.code code').textContent(), 'Copy copies something else');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.waitForFunction(() => !document.querySelector('.brush canvas'));
    check(await page.locator('.brush svg').isVisible(), 'no picture for people who want less motion');
  });
  await open({ viewport: { width: 1360, height: 900 }, reducedMotion: 'reduce' }, async (page) => {
    await page.waitForTimeout(300);
    check(await canvases(page) === 0 && await page.locator('.brush svg').isVisible(), 'the brush moves for people who want less motion');
  });
  await open({ viewport: { width: 390, height: 844 }, javaScriptEnabled: false }, async (page) => {
    check(await page.locator('.brush svg').isVisible(), 'no picture without scripts');
    check(!(await page.locator('[data-copy]').isVisible()), 'a button without a script behind it');
    await page.locator('summary').click();
    check(await page.locator('.narrow').getByRole('link', { name: 'Speed' }).isVisible(), 'no menu without scripts');
  });
  await open({ viewport: { width: 390, height: 844 } }, async (page) => {
    const summary = page.locator('summary'), entry = page.locator('.narrow').getByRole('link', { name: 'Speed' });
    await summary.focus();
    await page.keyboard.press('Enter');
    await entry.waitFor();
    if (shots) await page.screenshot({ path: `${shots}/menu.png` });
    await page.keyboard.press('Escape');
    await entry.waitFor({ state: 'hidden' });
    check(await summary.evaluate((el) => el === document.activeElement), 'Escape leaves the keyboard nowhere');
    await summary.click();
    await entry.click();
    await entry.waitFor({ state: 'hidden' });
    check(page.url().endsWith('/#speed'), 'the menu does not lead to the speed table');
  });
} finally {
  await browser.close();
  server.closeAllConnections();
  server.close();
}
if (problems.length) {
  console.error([...new Set(problems)].join('\n'));
  process.exit(1);
}
console.log(`website: ${WIDTHS.length} widths, light and dark, 0 problems`);
