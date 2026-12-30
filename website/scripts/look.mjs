#!/usr/bin/env node
// Opens the finished website in a browser, at every size and in both looks, and says what is wrong.
// Uses the browser and axe of e2e/ (cd e2e && npm ci). CHROMIUM=/path/to/one takes another browser.
//
//   node website/scripts/build.mjs && node website/scripts/look.mjs [folder for screenshots]
import { mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { inspect } from '../../e2e/support/axe.ts';
import { LANGUAGES } from '../src/page.mjs';
import { PAGES } from '../src/pages/index.mjs';
import { address } from '../src/shared.mjs';
import { serve } from './serve.mjs';

const { chromium } = createRequire(fileURLToPath(new URL('../../e2e/package.json', import.meta.url)))('playwright-core');
const shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });
/** Each start page, and one for a wrong address. */
const PATHS = [...LANGUAGES.map(({ path }) => path), '/nothing'];
const WIDTHS = [320, 390, 640, 768, 861, 1121, 1360, 1920];
/** The pages below them: in English at three widths and in both looks, in the other languages at the narrowest and on a desk. `ONLY=pricing,migrate` looks at some. */
const only = process.env.ONLY?.split(',');
const BELOW = PAGES.filter(({ id }) => !only || only.includes(id)).flatMap(({ id }) => LANGUAGES.flatMap((t, i) => (i ? [320, 1360] : [320, 861, 1360]).flatMap((width) => (i ? ['light'] : ['light', 'dark']).map((look) => [address(t, id), width, look]))));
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
/** What is on the screen there, as "red,green,blue": how often. Decoded by a page of its own. */
const eye = await browser.newPage();
async function colors(page, selector) {
  const png = await page.locator(selector).screenshot();
  return eye.evaluate(async (data) => {
    const picture = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const g = new OffscreenCanvas(picture.width, picture.height).getContext('2d');
    g.drawImage(picture, 0, 0);
    const { data: bytes } = g.getImageData(0, 0, picture.width, picture.height), found = {};
    for (let i = 0; i < bytes.length; i += 4) {
      const color = `${bytes[i]},${bytes[i + 1]},${bytes[i + 2]}`;
      found[color] = (found[color] ?? 0) + 1;
    }
    return found;
  }, png.toString('base64'));
}
/** Buttons and links of the top that something else covers, one pixel inside each edge. */
const covered = (page) => page.evaluate(() => [...document.querySelectorAll('.button, .top a, summary')].filter((el) => el.checkVisibility()).flatMap((el) => {
  el.scrollIntoView({ block: 'nearest', behavior: 'instant' });
  const { left, right, top, bottom } = el.getBoundingClientRect(), x = (left + right) / 2, y = (top + bottom) / 2;
  return [[x, top + 1], [x, bottom - 1], [left + 1, y], [right - 1, y]].flatMap(([x, y]) => {
    const there = document.elementFromPoint(x, y);
    return el.contains(there) ? [] : [`${el.textContent.trim()} lies under ${there?.tagName} at ${Math.round(x)}, ${Math.round(y)}`];
  });
}));
/** How many frames the brush draws in half a second. */
const frames = (page) => page.evaluate(() => new Promise((done) => {
  let drawn = 0;
  const { prototype } = CanvasRenderingContext2D, clear = prototype.clearRect;
  prototype.clearRect = function (...box) { drawn++; return clear.apply(this, box); };
  setTimeout(() => { prototype.clearRect = clear; done(drawn); }, 500);
}));

try {
  const views = [...(only ? [] : WIDTHS.flatMap((width) => ['light', 'dark'].flatMap((look) => PATHS.map((path) => [path, width, look])))), ...BELOW];
  // Four at a time.
  await Promise.all(Array.from({ length: 4 }, async () => {
    for (let view = views.shift(); view; view = views.shift()) {
      const [path, width, colorScheme] = view;
      const where = `${path} ${width} ${colorScheme}`;
      await open({ viewport: { width, height: 900 }, colorScheme, reducedMotion: 'reduce' }, async (page) => {
        // Pictures further down load when they are near.
        const pictures = await page.evaluate(async () => {
          for (const image of document.images) image.loading = 'eager';
          return (await Promise.all([...document.images].map((image) => image.decode().then(() => '', () => image.currentSrc)))).filter(Boolean);
        });
        check(!pictures.length, `${where}: no picture at ${pictures}`);
        // The width in the page is that of the app when the picture was taken, so this says how much smaller its words are.
        const tiny = await page.evaluate(() => [...document.querySelectorAll('figure picture, .sites a')].flatMap((picture) => {
          const image = picture.querySelector('img'), used = [...picture.querySelectorAll('source')].find((one) => matchMedia(one.media).matches) ?? image;
          const scale = image.getBoundingClientRect().width / used.getAttribute('width');
          return scale < 0.7 ? [`${image.currentSrc.split('/').at(-1)} at ${Math.round(scale * 100)} %`] : [];
        }));
        check(!tiny.length, `${where}: too small to read: ${tiny}`);
        check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: scrolls sideways`);
        for (const found of await inspect(page, { headings: true })) problems.push(`${where}: ${typeof found === 'string' ? found : JSON.stringify(found)}`);
        if (shots) await page.screenshot({ path: `${shots}/${path === '/' ? 'home' : path.slice(1).replaceAll('/', '-')}-${width}-${colorScheme}.png`, fullPage: true });
      }, path);
    }
  }));

  // The small shop of /playground, with the keyboard alone: visitors see a change when it is published, and what somebody types stays text.
  if (!only || only.includes('playground')) {
    for (const [t, width, colorScheme] of [[LANGUAGES[0], 320, 'light'], [LANGUAGES[1], 320, 'dark'], [LANGUAGES[2], 1360, 'light'], [LANGUAGES[0], 1360, 'dark']]) {
      await open({ viewport: { width, height: 900 }, colorScheme, reducedMotion: 'reduce' }, async (page) => {
        const { texts, say } = PAGES.find(({ id }) => id === 'playground').words[t.lang].model, where = `playground ${t.lang} ${width}`;
        const mine = page.locator('.mine [data-text=price1]'), theirs = page.locator('.half:last-child [data-text=price1]'), field = page.locator('.mine textarea'), [, old] = texts.price1;
        const says = async (state) => check(await page.locator('.state span').textContent() === say[state], `${where}: it does not say "${say[state]}"`);
        const type = async (text, key = 'Enter') => { await mine.press('Enter'); await field.fill(text); await field.press(key); };
        const asked = [];
        // Pictures further down load when they are near.
        page.on('request', (request) => /\/assets\/[\w-]+\.webp$/.test(request.url()) || asked.push(request.url()));
        await page.locator('.mine .publish').press('Enter');
        await says('nothing');
        await type('99', 'Escape');
        await type(' ');
        check(await mine.textContent() === old, `${where}: Escape or an empty field changes the price`);
        const typed = '<img src=x onerror=alert(1)> 15 € and-a-word-that-is-longer-than-the-phone';
        await type(typed);
        await says('changed');
        check(await mine.evaluate((el) => el === document.activeElement), `${where}: Enter leaves the keyboard nowhere`);
        check(await mine.getAttribute('aria-label') === `${texts.price1[0]}: ${typed}`, `${where}: the button has the old name`);
        check(await theirs.textContent() === old, `${where}: visitors see what is not published`);
        await page.locator('.mine [value=green]').press('ArrowRight');
        for (const found of await inspect(page, { headings: true })) problems.push(`${where}, changed: ${found}`);
        await page.locator('.mine .publish').press('Enter');
        await says('published');
        check(await theirs.textContent() === typed && !await page.locator('.model [onerror]').count(), `${where}: visitors do not see the text as it was typed`);
        check(await page.locator('.half:last-child .shop').getAttribute('data-color') === 'red', `${where}: visitors do not see the new color`);
        check((await page.locator('.model td').allTextContents()).slice(0, 2).join() === [old, typed].join(), `${where}: before and now are not there`);
        for (const found of await inspect(page, { headings: true })) problems.push(`${where}, published: ${found}`);
        if (shots) await page.locator('.model').screenshot({ path: `${shots}/playground-published-${t.lang}-${width}.png` });
        await page.locator('.mine .undo').press('Enter');
        await page.locator('.mine .undo').press('Enter');
        check(await mine.textContent() === old, `${where}: Undo does not bring back the price`);
        await says('changed');
        check(!asked.length, `${where}: asked for ${asked}`);
      }, address(t, 'playground'));
    }
    await open({ viewport: { width: 320, height: 900 }, javaScriptEnabled: false }, async (page) => {
      check(await page.locator('.model button, .model input, .waits').filter({ visible: true }).count() === 0, 'playground: something to press without a script behind it');
      check(await page.locator('.half:last-child .shop').isVisible() && await page.locator('noscript p').isVisible(), 'playground: nothing to see without scripts');
      if (shots) await page.screenshot({ path: `${shots}/playground-no-script.png` });
    }, '/playground');
  }

  if (only) {
    console.log([...new Set(problems)].join('\n') || `${only}: 0 problems`);
    process.exit(problems.length ? 1 : 0);
  }

  // Every page of the examples, as the website serves them.
  const { default: examples } = await import('../data/examples.json', { with: { type: 'json' } });
  for (const width of [390, 1360]) {
    await open({ viewport: { width, height: 900 }, reducedMotion: 'reduce' }, async (page) => {
      const waiting = examples.map(({ id }) => `/examples/${id}/`), seen = new Set();
      while (waiting.length) {
        const path = waiting.pop();
        if (seen.has(path)) continue;
        seen.add(path);
        check((await page.goto(base + path)).ok(), `${path} is not there`);
        waiting.push(...await page.evaluate(() => [...document.links].map((one) => new URL(one.href)).filter((to) => to.origin === location.origin && to.pathname.startsWith('/examples/')).map((to) => to.pathname)));
        check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${path} ${width}: scrolls sideways`);
        check(await page.evaluate(async () => {
          for (const image of document.images) image.loading = 'eager';
          return (await Promise.all([...document.images].map((image) => image.decode().then(() => true, () => false)))).every(Boolean);
        }), `${path}: a picture is missing`);
        check(await page.evaluate(() => getComputedStyle(document.querySelector('.gesso-example')).backgroundColor) === 'rgb(20, 21, 19)', `${path}: has no styles`);
        if (shots && examples.some(({ id }) => path === `/examples/${id}/`)) await page.screenshot({ path: `${shots}/${path.split('/')[2]}-${width}.png` });
      }
      check(seen.size > 20, `only ${seen.size} pages of examples`);
    }, '/examples/blog/');
  }

  // With the brush alive, whose canvas is larger than its place.
  for (const width of WIDTHS) {
    await open({ viewport: { width, height: 900 } }, async (page) => {
      await page.locator('.brush.live canvas').waitFor();
      for (const one of await covered(page)) problems.push(`${width}: ${one}`);
    });
  }
  // People who set larger text in their browser get it.
  for (const width of [320, 390, 768, 1360]) {
    await open({ viewport: { width, height: 900 }, reducedMotion: 'reduce' }, async (page) => {
      const sizes = () => page.evaluate(() => Object.fromEntries(['body', 'h1', 'h2', '.lead p', '.rows dt', '.note', 'pre', '.button'].map((one) => [one, parseFloat(getComputedStyle(document.querySelector(one)).fontSize)])));
      const before = await sizes();
      const devtools = await page.context().newCDPSession(page);
      await devtools.send('Page.enable');
      await devtools.send('Page.setFontSizes', { fontSizes: { standard: 32, fixed: 26 } });
      await page.reload();
      for (const [one, size] of Object.entries(await sizes())) {
        // The large words end where the window does.
        check(size >= before[one] * (/^h/.test(one) ? 1.1 : 1.5), `${width}: ${one} stays at ${size} px with larger text`);
      }
      check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${width}: scrolls sideways with larger text`);
      if (shots) await page.screenshot({ path: `${shots}/large-text-${width}.png`, fullPage: true });
    });
  }
  // The dot has its color in both looks, still and alive, and the ink follows the look.
  for (const reducedMotion of ['reduce', 'no-preference']) {
    await open({ viewport: { width: 1360, height: 900 }, deviceScaleFactor: 2, reducedMotion }, async (page) => {
      for (const [colorScheme, ink] of [['light', '20,21,19'], ['dark', '241,242,238']]) {
        await page.emulateMedia({ colorScheme });
        await page.waitForTimeout(3000);
        const found = await colors(page, '.brush');
        const [hot] = Object.entries(found).filter(([color]) => { const [red, , blue] = color.split(','); return red - blue > 90; }).sort((a, b) => b[1] - a[1])[0] ?? ['no color'];
        check(hot === '255,72,35', `the dot is ${hot}: ${colorScheme}, motion ${reducedMotion}`);
        check(found[ink] > 100, `the brush is not drawn in ${ink}: ${colorScheme}, motion ${reducedMotion}`);
      }
    });
  }
  // A slow script: the finished picture is there, and comes to life without going away first.
  await open({ viewport: { width: 390, height: 844 } }, async (page) => {
    await page.route('**/brush-*.js', async (route) => {
      await new Promise((done) => setTimeout(done, 1800));
      await route.continue();
    });
    await page.reload();
    await page.waitForFunction(() => getComputedStyle(document.querySelector('.brush svg')).visibility === 'visible');
    const least = await page.evaluate(() => new Promise((done) => {
      let least = Infinity;
      const until = performance.now() + 3000, look = () => {
        const still = getComputedStyle(document.querySelector('.brush svg')), canvas = document.querySelector('.brush canvas');
        if (still.display === 'none' || still.visibility === 'hidden') {
          const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
          let ink = 0;
          for (let i = 3; i < data.length; i += 4) if (data[i]) ink++;
          least = Math.min(least, ink);
        }
        if (performance.now() < until) requestAnimationFrame(look);
        else done(least);
      };
      look();
    }));
    check(Number.isFinite(least), 'the brush never came to life after a slow start');
    check(least > 2000, `the finished brush went away again: ${least} pixels were left of it`);
  });
  // Programs that take a picture of a page may never give it a frame.
  await open({ viewport: { width: 1360, height: 900 } }, async (page) => {
    await page.addInitScript(() => { window.requestAnimationFrame = () => 1; });
    await page.reload();
    await page.waitForTimeout(1500);
    check(await page.locator('.brush svg').isVisible(), 'no brush where the page gets no frames');
  });
  await open({ viewport: { width: 1360, height: 900 } }, async (page) => {
    await page.emulateMedia({ media: 'print' });
    check(!(await page.locator('.top .narrow, .top .wide, .brush, .button').filter({ visible: true }).count()), 'buttons and menus are printed');
    // Printers leave out backgrounds. Then light words are words on white paper.
    // The dark band is there once the systems were measured.
    const band = await page.evaluate(() => { const h2 = document.querySelector('.dark h2'); return h2 && getComputedStyle(h2).color; });
    check(band === null || band === 'rgb(20, 21, 19)', 'light words are printed');
    if (shots) await page.pdf({ path: `${shots}/print.pdf`, format: 'A4' });
  });

  await open({ viewport: { width: 1360, height: 900 } }, async (page) => {
    await page.locator('.brush.live canvas').waitFor();
    await page.waitForTimeout(3500);
    check(await frames(page) === 0, 'the brush draws although nothing moves');
    const box = await page.locator('.brush').boundingBox();
    await page.mouse.move(box.x + 100, box.y + 100);
    check(await frames(page) > 0, 'the brush does not follow the pointer');
    for (const [name, place] of [['Copy the prompt', '.agent'], ['Copy', '#install']]) {
      const part = page.locator(place);
      await part.getByRole('button', { name, exact: true }).click();
      await part.getByRole('button', { name: 'Copied' }).waitFor();
      check(await page.evaluate(() => document.querySelector('[role=status]')?.textContent) === 'Copied', `${name}: nobody hears that it was copied`);
      check(await page.evaluate(() => navigator.clipboard.readText()) === await part.locator('.code code').textContent(), `${name}: copies something else`);
      await part.getByRole('button', { name, exact: true }).waitFor();
    }
    check(!(await page.locator('.agent .prompt').isVisible()), 'the prompt is shown although it was copied');
    await page.evaluate(() => { navigator.clipboard.writeText = () => Promise.reject(new Error('no')); });
    await page.getByRole('button', { name: 'Copy the prompt' }).click();
    check(await page.locator('.agent .prompt').isVisible(), 'nobody can select the prompt when it cannot be copied');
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
    await page.locator('.narrow > summary').click();
    await page.locator('.narrow .fold summary').first().click();
    check(await page.locator('.narrow').getByRole('link', { name: 'Examples' }).isVisible(), 'no menu without scripts');
    await page.locator('.narrow .languages summary').click();
    await page.locator('.narrow').getByRole('link', { name: 'Español' }).click();
    check(await page.evaluate(() => document.documentElement.lang) === 'es', 'without scripts nobody gets to another language');
  });
  await open({ viewport: { width: 390, height: 844 } }, async (page) => {
    const summary = page.locator('.narrow > summary'), entry = page.locator('.narrow').getByRole('link', { name: 'Examples' }), folds = page.locator('.narrow .fold summary');
    await summary.focus();
    await page.keyboard.press('Enter');
    await folds.first().waitFor();
    if (shots) await page.screenshot({ path: `${shots}/menu.png` });
    // One Escape for the list, and one more for the menu.
    await folds.first().press('Enter');
    await entry.waitFor();
    await page.keyboard.press('Escape');
    await entry.waitFor({ state: 'hidden' });
    check(await folds.first().evaluate((el) => el === document.activeElement), 'Escape leaves the keyboard nowhere in the menu');
    await page.keyboard.press('Escape');
    await folds.first().waitFor({ state: 'hidden' });
    check(await summary.evaluate((el) => el === document.activeElement), 'Escape leaves the keyboard nowhere');
    // A list that is open does not close while a finger goes to the next one.
    await summary.click();
    for (const fold of await folds.all()) await fold.click();
    check(await page.locator('.narrow .fold[open]').count() === await folds.count(), 'the next list of the menu does not open');
    for (const found of await inspect(page, { headings: true })) problems.push(`the open menu of a phone: ${typeof found === 'string' ? found : JSON.stringify(found)}`);
    if (shots) await page.screenshot({ path: `${shots}/menu-open.png`, fullPage: true });
    await entry.click();
    await entry.waitFor({ state: 'hidden' });
    check(page.url().endsWith('/#examples'), 'the menu leads nowhere');
    await page.evaluate(async () => {
      for (let y = -1; y !== scrollY || !y;) {
        y = scrollY;
        await new Promise((done) => setTimeout(done, 150));
      }
    });
    check(await page.evaluate(() => [...document.querySelectorAll('h2')].some((h) => { const { top } = h.getBoundingClientRect(); return top >= 0 && top < innerHeight / 2; })), '"Examples" leads to a place without a heading');
    // On with the keyboard, past the last entry.
    await page.evaluate(() => scrollTo({ top: 0, behavior: 'instant' }));
    await summary.focus();
    await page.keyboard.press('Enter');
    for (let i = await page.locator('.narrow > nav').locator('a, summary').filter({ visible: true }).count() + 1; i; i--) await page.keyboard.press('Tab');
    check(!(await summary.locator('..').evaluate((el) => el.open)), 'the menu stays open behind the keyboard');
  });
  // The lists beside each other on a desk, at the narrowest place for them and on a wide one, in every language.
  for (const width of [1121, 1360]) for (const t of LANGUAGES) for (const colorScheme of ['light', 'dark']) {
    await open({ viewport: { width, height: 900 }, colorScheme, reducedMotion: 'reduce' }, async (page) => {
      await page.goto(`${base}${t.path}pricing`);
      const where = `the lists at the top, ${width} ${colorScheme} ${t.lang}`, folds = page.locator('.wide .fold');
      check(await page.locator('.top').evaluate((el) => el.offsetHeight < 90 && document.documentElement.scrollWidth <= innerWidth), `${where}: they do not fit on one line`);
      check(await page.locator('.wide [aria-current=page]').innerText() === t.pricing, `${where}: this page is not marked`);
      for (let i = 0; i < await folds.count(); i++) {
        const fold = folds.nth(i), list = fold.locator('.list');
        check(!(await list.isVisible()), `${where}: a list is open before anybody asks`);
        await fold.locator('summary').click();
        await list.waitFor();
        check(await page.locator('.wide .fold[open]').count() === 1, `${where}: two lists are open`);
        check(await list.evaluate((el) => { const { left, right } = el.getBoundingClientRect(); return left >= 0 && right <= innerWidth; }), `${where}: a list leaves the window`);
        for (const found of await inspect(page, { headings: true })) problems.push(`${where}: ${typeof found === 'string' ? found : JSON.stringify(found)}`);
        if (shots && colorScheme === 'light') await page.screenshot({ path: `${shots}/top-${width}-${t.lang}-${i}.png`, clip: { x: 0, y: 0, width, height: 560 } });
      }
      await page.keyboard.press('Escape');
      await folds.last().locator('.list').waitFor({ state: 'hidden' });
      check(await folds.last().locator('summary').evaluate((el) => el === document.activeElement), `${where}: Escape leaves the keyboard nowhere`);
      await page.keyboard.press('Enter');
      await folds.last().locator('.list').waitFor();
      await page.mouse.click(5, 600);
      check(!(await folds.last().locator('.list').isVisible()), `${where}: a list stays open`);
      await folds.first().locator('summary').click();
      await folds.first().getByRole('link').last().click();
      await page.waitForURL(`${base}${t.path}security`);
    });
  }
  // The choice of a language: on a desk beside the links, on a phone in the menu. The page that opens says which language it is in.
  for (const [width, inside] of [[320, '.narrow '], [390, '.narrow '], [861, '.narrow '], [1121, '.top > '], [1360, '.top > ']]) {
    for (const colorScheme of ['light', 'dark']) {
      await open({ viewport: { width, height: 900 }, colorScheme, reducedMotion: 'reduce' }, async (page) => {
        for (const { lang, name, path, languages } of [...LANGUAGES.slice(1), LANGUAGES[0]]) {
          const before = await page.evaluate(() => document.documentElement.lang), where = `${width} ${colorScheme}, ${before} to ${lang}`;
          if (inside === '.narrow ') await page.locator('.narrow > summary').click();
          const choice = page.locator(`${inside}.languages`), button = choice.locator('summary'), entry = choice.getByRole('link', { name, exact: true });
          const own = LANGUAGES.find((one) => one.lang === before);
          check((await button.innerText()).replace(/\s+/g, ' ').trim() === `${own.languages}: ${own.name}`, `${where}: the button says ${await button.innerText()}`);
          check(!(await entry.isVisible()), `${where}: the list is open before anybody asks`);
          await button.focus();
          await page.keyboard.press('Enter');
          await entry.waitFor();
          check(await choice.locator('li').count() === LANGUAGES.length, `${where}: a language is missing`);
          check(await choice.locator('[aria-current]').getAttribute('lang') === before, `${where}: another language is marked`);
          check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: the list scrolls sideways`);
          check(await choice.locator('ul').evaluate((el) => { const { left, right } = el.getBoundingClientRect(); return left >= 0 && right <= innerWidth; }), `${where}: the list leaves the window`);
          for (const found of await inspect(page, { headings: true })) problems.push(`${where}: ${typeof found === 'string' ? found : JSON.stringify(found)}`);
          if (shots) await page.screenshot({ path: `${shots}/languages-${width}-${colorScheme}-${before}.png` });
          await page.keyboard.press('Escape');
          await entry.waitFor({ state: 'hidden' });
          check(await button.evaluate((el) => el === document.activeElement), `${where}: Escape leaves the keyboard nowhere`);
          await button.click();
          await entry.click();
          await page.waitForURL(base + path);
          check(await page.evaluate(() => document.documentElement.lang) === lang, `${where}: the page says it is in another language`);
        }
        if (inside !== '.narrow ') {
          await page.locator('.top > .languages summary').click();
          await page.mouse.click(5, 600);
          check(!(await page.locator('.top > .languages ul').isVisible()), `${width}: the list stays open`);
        }
      });
    }
  }
  // The keyboard stops at a box only if there is something to scroll, and says what it is.
  for (const width of WIDTHS) {
    await open({ viewport: { width, height: 900 } }, async (page) => {
      await page.waitForTimeout(200);
      for (const one of await page.evaluate(() => [...document.querySelectorAll('pre, .scroll')].filter((el) => el.hasAttribute('tabindex') !== el.scrollWidth > el.clientWidth || !el.hasAttribute('role')).map((el) => el.tagName))) problems.push(`${width}: ${one} is a stop for nothing, cannot be scrolled with the keyboard, or has no name`);
    });
  }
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
