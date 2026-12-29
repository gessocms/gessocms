// The editor in the other languages: how somebody gets it, and whether their longer words have room.
import type { Browser, Page } from 'playwright-core';
import { SETTINGS_SCREENS, SITE_SCREENS } from '../../editor/src/pages/tabs.ts';
import { call, publishAndVisit, withSite } from './parity.ts';

const LANGUAGES = ['pt-BR', 'es'];
const spoken = (page: Page) => page.evaluate(() => document.documentElement.lang);

/** One person changes the language of the editor in their account, works in it, and goes back. */
export function changeLanguage(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'journal', async (site) => {
    const { base, editor, pages } = site;
    const errors: string[] = [];
    editor.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
    editor.on('pageerror', (error) => errors.push(error.message));
    const home = pages.find((page) => !page.slug)!;
    await publishAndVisit(site, home);
    await editor.goto(`${base}/editor/?tab=Account`);
    await editor.getByLabel('Language of the editor').selectOption({ label: 'Português (Brasil)' });
    await editor.getByRole('heading', { level: 1, name: 'Conta', exact: true }).waitFor();
    const lang = await spoken(editor);
    const loaded = await editor.evaluate(() => performance.getEntriesByType('resource').map(({ name }) => new URL(name).pathname));
    const others = loaded.filter((path) => path.endsWith('.js') && !path.startsWith('/editor/pt-BR/'));

    await editor.goto(`${base}/editor/?tab=Analytics`);
    await editor.getByRole('heading', { level: 1, name: 'Estatísticas', exact: true }).waitFor();
    // What the server says too: another page has this address.
    const seen = errors.splice(0);
    const other = await call<{ id: string }>(editor, 'POST', '/api/editor/pages', { site_id: (await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites')).sites[0].id, title: 'Another', slug: 'another' });
    const refused = await editor.evaluate(async ({ id, slug }) => {
      const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
      const res = await fetch(`/api/editor/pages/${id}`, { method: 'PATCH', headers: { 'content-type': 'application/json', 'x-csrf-token': csrf }, body: JSON.stringify({ slug }) });
      return [res.status, ((await res.json()) as { message?: string }).message];
    }, { id: other.id, slug: pages.find((page) => page.slug)!.slug });
    errors.splice(0);

    // The canvas has an origin of its own, and needs the scripts of this language too.
    const tools = editor.waitForResponse((res) => res.url().endsWith('/editor/pt-BR/assets/hands.js'));
    await editor.goto(`${base}/editor/?page=${home.id}`);
    const canvas = (await tools).status();
    // Nothing of it is in the site.
    const { revision } = await call<{ revision: number }>(editor, 'GET', `/api/editor/pages/${home.id}`);

    await editor.goto(`${base}/editor/?tab=Account`);
    await editor.getByLabel('Idioma do editor').selectOption({ label: 'English' });
    await editor.getByRole('heading', { level: 1, name: 'Account', exact: true }).waitFor();
    return { lang, others, refused, canvas, changed: revision, back: await spoken(editor), errors: [...seen, ...errors] };
  });
}

/** A browser that asks for Spanish gets it at once. Where somebody chose English before, the sign-in page offers Spanish. */
export function offerLanguage(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'blank', async ({ base }) => {
    const context = await browser.newContext({ locale: 'es-MX' });
    try {
      await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
      const page = await context.newPage();
      const offers = page.getByRole('button', { name: /^Contin/ });
      await page.goto(`${base}/editor/`);
      await page.getByLabel('Contraseña', { exact: true }).waitFor();
      const [first, none] = [await spoken(page), await offers.allInnerTexts()];
      await context.addCookies([{ name: 'gesso_language', value: 'en', domain: new URL(base).hostname, path: '/editor' }]);
      await page.reload();
      await page.getByRole('button', { name: 'Continuar en español' }).waitFor();
      const before = await spoken(page);
      await page.getByRole('button', { name: 'Continuar en español' }).click();
      await page.getByLabel('Contraseña', { exact: true }).waitFor();
      return { first, none, before, after: await spoken(page), offers: await offers.allInnerTexts() };
    } finally {
      await context.close();
    }
  });
}

/** The bar of a page that is online and has changes says the most. Tells where the saved note stands over the buttons beside it. */
export function savedNote(browser: Browser, bin: string): Promise<string[]> {
  return withSite(browser, bin, 'journal', async (site) => {
    const { base, editor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    await publishAndVisit(site, home);
    await call(editor, 'PATCH', `/api/editor/pages/${home.id}`, { title: 'Start' });
    const wrong: string[] = [];
    for (const language of ['en', ...LANGUAGES]) {
      await editor.context().addCookies([{ name: 'gesso_language', value: language, url: `${base}/editor/` }]);
      await editor.setViewportSize({ width: 1440, height: 900 });
      await editor.goto(`${base}/editor/?page=${home.id}`);
      await editor.locator('.save-state[data-state=saved]').waitFor();
      await editor.locator('.edit-status').getByText({ en: 'Changes not published', 'pt-BR': 'não publicadas', es: 'sin publicar' }[language]!).first().waitFor();
      for (const width of [761, 768, 820, 1024, 1120, 1121]) {
        await editor.setViewportSize({ width, height: 900 });
        await editor.waitForTimeout(200);
        const [status, note, buttons] = await editor.evaluate(() => ['.edit-status', '.save-state', '.history'].map((part) => {
          const el = document.querySelector(`.topbar ${part}`)!;
          const { left } = el.getBoundingClientRect();
          return { left, right: left + el.scrollWidth, shown: el.checkVisibility() };
        }));
        if (note.shown && (note.right > buttons.left + 1 || status.right > note.left + 1)) wrong.push(`${language} ${width}`);
      }
    }
    return wrong;
  });
}

/** Texts that do not fit where they stand. Runs inside the page, so it can use nothing from this module. */
export function cutOff(): string[] {
  const found: string[] = [];
  const tell = (el: Element, text: string) => `${el.tagName.toLowerCase()}${typeof el.className === 'string' && el.className ? '.' + el.className.trim().split(/\s+/)[0] : ''} "${text.trim().replace(/\s+/g, ' ').slice(0, 60)}"`;
  const ruler = document.createElement('canvas').getContext('2d')!;
  const needs = (el: Element, text: string) => {
    const style = getComputedStyle(el);
    ruler.font = style.font;
    return ruler.measureText(text).width + parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  };
  for (const el of document.body.querySelectorAll('*')) {
    if (el.closest('script, style, noscript, [title]') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || el.clientWidth <= 1) continue;
    const text = [...el.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent).join('');
    // On a phone the calendar has a dot in the place of each name.
    if (text.trim() && getComputedStyle(el).color !== 'rgba(0, 0, 0, 0)' && el.scrollWidth > el.clientWidth + 1 && ['hidden', 'clip'].includes(getComputedStyle(el).overflowX)) found.push(tell(el, text));
    if (el instanceof HTMLSelectElement && el.selectedOptions[0] && needs(el, el.selectedOptions[0].text) > el.clientWidth + 1) found.push(tell(el, el.selectedOptions[0].text));
    if (el instanceof HTMLInputElement && el.placeholder && !el.value && needs(el, el.placeholder) > el.clientWidth + 1) found.push(tell(el, el.placeholder));
  }
  // A word that goes on in the next line.
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const el = node.parentElement?.closest('button, a, summary, label, legend, th, h1, h2, h3');
    if (!el?.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || el.clientWidth === 1) continue;
    // An address may go on in the next line anywhere.
    if (/^https?:/.test(el.textContent!.trim())) continue;
    for (const { 0: word, index } of node.data.matchAll(/\p{L}{3,}/gu)) {
      const range = document.createRange();
      range.setStart(node, index);
      range.setEnd(node, index + word.length);
      if (new Set([...range.getClientRects()].filter(({ width }) => width > 1).map(({ top }) => Math.round(top))).size > 1) found.push(tell(el, `${word} in “${el.textContent}”`));
    }
  }
  const page = document.documentElement;
  if (page.scrollWidth > page.clientWidth) found.push(`the page is ${page.scrollWidth - page.clientWidth}px too wide`);
  return found;
}

/** Every screen in the languages whose words are longer than English, on a phone and on a computer. */
export function checkLanguages(browser: Browser, bin: string): Promise<{ opened: number; problems: string[] }> {
  return withSite(browser, bin, 'journal', async (site) => {
    const { base, editor, pages } = site;
    await publishAndVisit(site, pages.find((page) => !page.slug)!);
    const found = new Set<string>();
    let opened = 0;
    for (const language of LANGUAGES) {
      await editor.context().addCookies([{ name: 'gesso_language', value: language, domain: 'localhost', path: '/editor' }]);
      for (const tab of [...SITE_SCREENS, ...SETTINGS_SCREENS])
        for (const width of [390, 1440]) {
          await editor.setViewportSize({ width, height: 900 });
          await editor.goto(`${base}/editor/?tab=${encodeURIComponent(tab)}`);
          await editor.locator('h1').first().waitFor();
          await editor.waitForLoadState('networkidle');
          if ((await spoken(editor)) !== language) found.add(`${tab} is not in ${language}`);
          for (const problem of await editor.evaluate(cutOff)) found.add(`${language}, ${tab}, ${width} px: ${problem}`);
          opened++;
        }
    }
    return { opened, problems: [...found] };
  });
}
