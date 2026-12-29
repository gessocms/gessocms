// The frame of the workspace: who sees which entries, where old addresses lead, the first run, and the screens of a working day.
import type { Browser, Page } from 'playwright-core';
import { inspect } from './axe.ts';
import { call, publishAndVisit, withServer, withSite, type Site } from './parity.ts';
import { button, join } from './screens.ts';

const entries = async (page: Page) => {
  await page.locator('.site-nav a').first().waitFor();
  await page.waitForLoadState('networkidle');
  return page.locator('.site-nav a .nav-label').allInnerTexts();
};
const siteOf = async (page: Page) => (await call<{ sites: { id: string }[] }>(page, 'GET', '/api/editor/sites')).sites[0].id;
const collectionsOf = async (page: Page) =>
  (await call<{ collections: { id: string; slug: string }[] }>(page, 'GET', `/api/editor/sites/${await siteOf(page)}/collections`)).collections;

/** The menu of each role, on a site with posts and a form. */
export function menus(browser: Browser, bin: string): Promise<Record<string, string[]>> {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const out: Record<string, string[]> = {};
    await editor.goto(`${base}/editor/`);
    out.withoutForm = await entries(editor);
    await call(editor, 'POST', `/api/editor/sites/${await siteOf(editor)}/forms`, { title: 'Ask us', fields: [{ label: 'Name', kind: 'text', required: true, options: [] }] });
    await editor.reload();
    out.owner = await entries(editor);
    for (const role of ['editor', 'contributor', 'reviewer', 'viewer']) {
      const person = await join(browser, site, role, `Ada ${role}`);
      await button(person, 'I’ve saved my key').click();
      out[role] = await entries(person);
      await person.context().close();
    }
    return out;
  });
}

/** Where addresses from bookmarks and old mail lead: the title of the screen, and the entry that is marked in the menu. */
export function oldAddresses(browser: Browser, bin: string): Promise<Record<string, [string, string]>> {
  return withSite(browser, bin, 'blog', async ({ base, editor }) => {
    const posts = (await collectionsOf(editor)).find((c) => c.slug === 'posts')!.id;
    const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `/api/editor/collections/${posts}/items`);
    const out: Record<string, [string, string]> = {};
    for (const [name, search] of [
      ...['Overview', 'Inbox', 'Plugins', 'Integrations', 'Themes', 'Navigation', 'Templates', 'Components', 'Collections', 'Forms', 'Webhooks', 'Mail', 'Audit log', 'Backups', 'Team', 'Marketplace', 'Calendar', 'Analytics', 'gone']
        .map((tab) => [tab, `tab=${encodeURIComponent(tab)}`]),
      ['a list', `collection=${posts}`],
      ['a post', `item=${items[0].id}`],
    ]) {
      await editor.goto(`${base}/editor/?${search}`);
      await editor.locator('main h1').first().waitFor();
      await editor.waitForLoadState('networkidle');
      const at = editor.locator('.site-nav [aria-current]');
      out[name] = [(await editor.locator('main h1').first().innerText()).trim(), (await at.count()) ? (await at.innerText()).trim() : ''];
    }
    return out;
  });
}

/** From the first screen of a new server to Home. */
export function firstRun(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withServer(bin, async (base) => {
    const context = await browser.newContext({ viewport: { width: 1360, height: 720 } });
    await context.route((to) => to.origin !== base, (route) => route.abort());
    const page = await context.newPage();
    const steps: Record<string, unknown> = {};
    await page.goto(`${base}/editor/`);
    await page.getByLabel('Your name').fill('Rosa Green');
    await page.getByLabel('Email').fill('rosa@gesso.test');
    const password = page.getByLabel('New password');
    await password.fill('short');
    await button(page, 'Show what you typed').click();
    steps.shown = [await password.getAttribute('type'), await page.getByLabel('Confirm password').count()];
    await button(page, 'Create account').click();
    const rule = page.getByRole('alert').filter({ hasText: '15 characters' });
    await rule.waitFor();
    steps.rule = /byte/i.test(await page.locator('form').innerText());
    await password.fill('four words of mine');
    await button(page, 'Create account').click();
    await button(page, 'I’ve saved my key').click();
    const name = page.getByLabel('Site name');
    await name.waitFor();
    const starters = await page.locator('.starter strong').allInnerTexts();
    const example = (await name.getAttribute('placeholder')) ?? '';
    steps.example = starters.filter((starter) => example.includes(starter));
    await name.fill('Rosa Flowers');
    await button(page, 'More starting points').click();
    const create = page.getByRole('button', { name: /^Create site/ });
    await page.locator('.starter').last().scrollIntoViewIfNeeded();
    steps.reach = await create.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight && el.getBoundingClientRect().top >= 0);
    await page.evaluate(() => scrollTo(0, 0));
    steps.reachAtTop = await create.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight);
    await page.locator('.starter.portfolio').click();
    await create.click();
    await page.getByRole('region', { name: 'Put your site online' }).waitFor();
    steps.home = await page.locator('.site-nav [aria-current]').innerText();
    await context.close();
    return steps;
  });
}

/** The screens somebody uses every day, at three widths in light and dark. */
export function checkDays(browser: Browser, bin: string): Promise<{ opened: number; problems: string[] }> {
  return withSite(browser, bin, 'blog', async (site: Site) => {
    const { base, editor, pages } = site;
    await publishAndVisit(site, pages.find((page) => !page.slug)!);
    const about = pages.find((page) => page.slug === 'about')!;
    const posts = (await collectionsOf(editor)).find((c) => c.slug === 'posts')!.id;
    const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `/api/editor/collections/${posts}/items`);
    const found = new Map<string, Set<string>>();
    let opened = 0;
    const look = async (page: Page, name: string, how: string) => {
      opened++;
      for (const problem of await inspect(page, { headings: false })) {
        const line = `${name}: ${problem}`;
        found.set(line, (found.get(line) ?? new Set()).add(how));
      }
    };
    const stops: [string, string, string][] = [
      ['Home', 'tab=Overview', '.home-columns'],
      ['a list', `collection=${posts}`, '.grid-row'],
      ['a post', `item=${items[0].id}`, '.item-body .ProseMirror'],
      ['Pages', 'tab=Pages', '.page-card'],
      ['Media', 'tab=Media', '.asset-library'],
      ['the page editor', `page=${about.id}`, '.quick-row >> nth=0'],
    ];
    const outside = await (await browser.newContext()).newPage();
    try {
      for (const colorScheme of ['light', 'dark'] as const) {
        for (const width of [390, 768, 1440]) {
          const how = `${colorScheme} ${width} px`;
          for (const page of [editor, outside]) {
            await page.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
            await page.setViewportSize({ width, height: 900 });
          }
          await outside.goto(`${base}/editor/`);
          await outside.getByLabel('Email').waitFor();
          await look(outside, 'signing in', how);
          for (const [name, search, ready] of stops) {
            await editor.goto(`${base}/editor/?${search}`);
            await editor.locator(ready).first().waitFor({ state: 'attached' });
            await editor.waitForLoadState('networkidle');
            await look(editor, name, how);
            if (name === 'a list' && width < 900) {
              await button(editor, 'Go to').click();
              await editor.locator('.site-nav').waitFor();
              await look(editor, 'Go to', how);
            }
          }
          await button(editor.locator('.topbar'), 'Publish').click();
          await editor.getByRole('dialog', { name: 'Put this page online' }).getByText('Also publish').waitFor();
          await look(editor, 'publishing', how);
        }
      }
    } finally {
      await outside.context().close();
    }
    return { opened, problems: [...found].map(([line, hows]) => `${line} (${[...hows].join(', ')})`) };
  });
}

const SCREENS = [
  'Overview', 'Analytics', 'Pages', 'Media', 'Forms', 'Account', 'Calendar', 'Themes', 'Navigation', 'Components', 'Templates', 'Collections',
  'Site settings', 'Team', 'AI settings', 'Marketplace', 'Webhooks', 'Integrations', 'Mail', 'Import', 'Backups', 'Activity', 'Audit log',
];

/** Where the title of each screen stands and how wide it is, at three widths of the window. */
export function measureFrame(browser: Browser, bin: string): Promise<{ titles: Record<string, string[]>; wrong: string[] }> {
  return withSite(browser, bin, 'blog', async ({ base, editor }) => {
    const posts = (await collectionsOf(editor)).find((c) => c.slug === 'posts')!.id;
    const titles: Record<string, string[]> = {};
    const wrong: string[] = [];
    for (const width of [1440, 768, 390]) {
      await editor.setViewportSize({ width, height: 900 });
      const places = new Set<string>();
      for (const [name, search] of [...SCREENS.map((tab) => [tab, `tab=${encodeURIComponent(tab)}`]), ['a list', `collection=${posts}`]]) {
        await editor.goto(`${base}/editor/?${search}`);
        await editor.locator('main h1').first().waitFor();
        await editor.waitForLoadState('networkidle');
        const seen = await editor.evaluate(() => {
          const [title, body, main] = ['main h1', '.screen-body', '#screen'].map((find) => document.querySelector<HTMLElement>(find)!);
          const { top, left } = title.getBoundingClientRect();
          const { paddingLeft, paddingRight } = getComputedStyle(main);
          return {
            count: document.querySelectorAll('main h1').length, at: `${Math.round(left)},${Math.round(top)}`,
            wide: Math.round(body.getBoundingClientRect().width), all: Math.round(main.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight)),
            over: document.documentElement.scrollWidth - innerWidth,
          };
        });
        places.add(seen.at);
        if (seen.count !== 1) wrong.push(`${name} at ${width} px has ${seen.count} titles`);
        if (![seen.all, Math.min(700, seen.all)].includes(seen.wide)) wrong.push(`${name} at ${width} px is ${seen.wide} px wide`);
        if (seen.over > 0) wrong.push(`${name} at ${width} px is ${seen.over} px wider than the window`);
      }
      titles[width] = [...places];
    }
    return { titles, wrong };
  });
}

/** The same screens for somebody who has the letters twice as large: which names are cut, and what is wider than the window. */
export async function largeLetters(browser: Browser, bin: string): Promise<string[]> {
  const large = await browser.browserType().launch({ args: ['--blink-settings=defaultFontSize=32,defaultFixedFontSize=26'] });
  try {
    return await withSite(large, bin, 'blog', async ({ base, editor, pages }) => {
      const posts = (await collectionsOf(editor)).find((c) => c.slug === 'posts')!.id;
      const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `/api/editor/collections/${posts}/items`);
      // The longest of the states: online, with changes that are not.
      const { root, slug } = await call<{ root: { id: string }; slug: string }>(editor, 'GET', `/api/editor/pages/${pages[0].id}`);
      await publishAndVisit({ base, editor, visitor: editor, pages, dir: '' }, { ...pages[0], slug });
      await call(editor, 'POST', `/api/editor/sites/${await siteOf(editor)}/pages/${pages[0].id}/changes`, {
        keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node: { id: '01J00000000000000000000T0G', kind: 'text', props: { text: 'More.' }, style: {}, children: [] } }],
      });
      await call(editor, 'POST', `/api/editor/items/${items[0].id}/publish`, {});
      await call(editor, 'PATCH', `/api/editor/items/${items[0].id}`, { set: { title: 'Another title' } });
      const wrong: string[] = [];
      for (const width of [1440, 390]) {
        await editor.setViewportSize({ width, height: 900 });
        for (const [name, search, ready] of [['Pages', 'tab=Pages', '.card-meta strong'], ['Home', 'tab=Overview', 'main h1'], ['the post', `item=${items[0].id}`, '.item-facts .state']]) {
          await editor.goto(`${base}/editor/?${search}`);
          await editor.locator(ready).first().waitFor();
          await editor.waitForLoadState('networkidle');
          const seen = await editor.evaluate(() => ({
            over: document.documentElement.scrollWidth - innerWidth,
            cut: [...document.querySelectorAll<HTMLElement>('.card-meta strong, .foot-bar .nav-label, .site-nav .nav-label')]
              .filter((one) => one.checkVisibility() && one.scrollWidth > one.clientWidth + 1).map((one) => one.innerText),
          }));
          if (seen.over > 0) wrong.push(`${name} at ${width} px is ${seen.over} px wider than the window`);
          if (seen.cut.length) wrong.push(`${name} at ${width} px cuts ${seen.cut.join(', ')}`);
        }
      }
      return wrong;
    });
  } finally {
    await large.close();
  }
}
