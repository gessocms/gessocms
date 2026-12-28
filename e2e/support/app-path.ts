// The whole way of an AI app: it reads the site and suggests through /mcp, a person reads the review and
// keeps it, and the app publishes what was kept. The app is this file; no real one is asked.
import type { Browser, Page } from 'playwright-core';
import { ask } from './connect.ts';
import { call, withSite } from './parity.ts';
import { button, join } from './screens.ts';
import { elsewhere, watched } from './suggestion.ts';

/** One tool of the site. What it says, and whether it refused. */
async function use(base: string, token: string, name: string, args: Record<string, unknown> = {}) {
  const { body } = await ask(base, token, { method: 'tools/call', params: { name, arguments: args } });
  if (!body?.result) throw new Error(`${name}: ${JSON.stringify(body)}`);
  return { text: body.result.content[0].text as string, refused: body.result.isError === true };
}
const done = async (...args: Parameters<typeof use>) => {
  const { text, refused } = await use(...args);
  if (refused) throw new Error(`${args[2]}: ${text}`);
  return text;
};
/** The [ref] of the line with these words. */
const refOf = (outline: string, words: string) => {
  const line = outline.split('\n').find((one) => one.includes(words));
  if (!line) throw new Error(`no line with ${words} in\n${outline}`);
  return /\[(\w+)\]/.exec(line)![1];
};
const live = (base: string, path: string) => fetch(base + path).then(async (r) => (r.ok ? r.text() : `${r.status}`));
/** The first page with its styles. */
async function styled(base: string) {
  const html = await live(base, '/');
  const sheets = [...html.matchAll(/href="([^"]+\.css)"/g)].map(([, href]) => live(base, new URL(href, base + '/').pathname));
  return [html, ...await Promise.all(sheets)].join('\n');
}
/** Publishing works behind the answer. */
async function until(what: () => Promise<boolean>) {
  for (let i = 0; !(await what()); i++) {
    if (i > 100) throw new Error('it did not come');
    await new Promise((next) => setTimeout(next, 100));
  }
}

export function letAnAppWork(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, visitor, pages }) => {
    const other = await elsewhere();
    try {
      for (const page of pages) await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`);
      await until(async () => (await live(base, '/prices/')).includes('€14'));
      const { key } = await call<{ key: string }>(editor, 'POST', '/api/editor/connect/keys', { name: 'Claude', level: 'publish', days: 30 });
      const tool = (name: string, args?: Record<string, unknown>) => done(base, key, name, args);

      // The app looks around and suggests five things in one change.
      const { body } = await ask(base, key, { method: 'tools/list' });
      const tools = body.result.tools.length as number;
      await tool('get_site');
      const found = await tool('find_content', { text: '€14' });
      const prices = await tool('read_content', { at: '/prices' });
      const first = await tool('edit_content', {
        note: 'Spring: new prices, a page for workshops, and the menu', rev: { '/prices': 1 },
        edits: [{ at: `/prices#${refOf(prices, '€14')}`, do: 'set', value: '€16' }],
      });
      const change = /ch_\w+/.exec(first)![0];
      const picture = `${other.url}/tulips.png?q=words+of+a+draft`;
      const file = /media\/\w+/.exec(await tool('add_media', { name: 'tulips.png', alt: 'Tulips on a table', url: picture, change }))![0];
      await tool('create_content', {
        kind: 'page', title: 'Workshops', description: 'Tie your own bunch.', change,
        blocks: [{ kind: 'section', blocks: [{ kind: 'heading', level: 1, text: 'Tie your own bunch' }, { kind: 'image', src: file, alt: 'Tulips on a table' }, { kind: 'text', text: 'Every *Saturday* at ten.' }] }],
      });
      const menu = (await call<{ links: { label: string; href: string }[] }>(editor, 'GET', `/api/editor/sites/${(await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites')).sites[0].id}/appearance`)).links;
      await tool('edit_site', {
        note: 'Spring: new prices, a page for workshops, and the menu', change,
        menu: [...menu.map(({ label, href }) => ({ label, to: href })), { label: 'Workshops', to: '/workshops' }],
        design: { 'color.accent': '#0c6b4d' }, redirects: [{ from: '/courses', to: '/workshops' }],
      });
      // Nothing of it is online, and the app cannot change that.
      const early = await use(base, key, 'publish_change', { change });
      const before = await live(base, '/');

      // The person reads it. Opening it asks nobody else for anything.
      const outside = await watched(editor);
      await editor.setViewportSize({ width: 1440, height: 1000 });
      await editor.goto(`${base}/editor/`);
      await editor.getByRole('listitem').filter({ hasText: 'Claude suggests' }).waitFor();
      await look(editor, 'home');
      await editor.getByRole('listitem').filter({ hasText: 'Claude suggests' }).getByRole('link', { name: /^Review: / }).click();
      await editor.getByRole('heading', { level: 1, name: /^Spring/ }).waitFor();
      await editor.locator('.review ins').first().waitFor();
      const page = editor.getByRole('article').filter({ hasText: '/workshops' }).first();
      await page.getByRole('button', { name: 'Show it on the page' }).click();
      const drawn = page.frameLocator('iframe[title="With the suggestion"]');
      await drawn.getByText('This picture comes with the suggestion').waitFor();
      const atOnce = await editor.getByText('Visitors see this as soon as you keep it.').count();
      await look(editor, 'review');
      await editor.setViewportSize({ width: 390, height: 844 });
      const wide = await editor.evaluate(() => document.documentElement.scrollWidth);
      await page.locator('.side-page').last().evaluate((el) => el.scrollIntoView({ block: 'center' }));
      await editor.waitForTimeout(400);
      await look(editor, 'review-phone');
      await editor.setViewportSize({ width: 1440, height: 1000 });
      const looked = [...outside, ...other.asked];

      await editor.getByRole('button', { name: /^Reply to Claude/ }).click();
      await editor.getByLabel('Reply to Claude').fill('Thank you, that is it.');
      await editor.getByRole('button', { name: 'Send', exact: true }).click();
      await editor.getByText('Thank you, that is it.').waitFor();
      const heard = (await tool('read_change', { change })).includes('Thank you, that is it.');

      // Keeping it loads the picture once. The color is online; the texts are not, and the menu leaves out
      // a page that nobody can open yet.
      // Not the button beside it, which says how many go online.
      await editor.getByRole('button', { name: /^Keep all(?!, \d)/ }).click();
      await editor.locator('.review-over').filter({ hasText: 'This was kept.' }).waitFor();
      await look(editor, 'kept');
      await until(async () => (await styled(base)).includes('#0c6b4d'));
      const between = { menu: (await live(base, '/')).includes('Workshops'), old: (await live(base, '/prices/')).includes('€14'), page: await live(base, '/workshops/') };

      // Whether visitors get a page at all is for a person to say, also after it was kept.
      const unseen = (await use(base, key, 'publish_change', { change })).text;
      const { pages: now } = await call<{ pages: { id: string; slug: string }[] }>(editor, 'GET', '/api/editor/pages');
      await call(editor, 'POST', `/api/editor/pages/${now.find(({ slug }) => slug === 'workshops')!.id}/publish`);
      const said = await tool('publish_change', { change });
      await until(async () => (await live(base, '/prices/')).includes('€16') && (await live(base, '/workshops/')).includes('Saturday'));
      await visitor.goto(`${base}/courses`);
      const landed = new URL(visitor.url()).pathname;
      const shown = await visitor.locator('img[alt="Tulips on a table"]').evaluate((img: HTMLImageElement) => img.decode().then(() => img.naturalWidth > 0 && new URL(img.src).pathname.startsWith('/media/')));
      const scripts = await visitor.locator('script:not([type="application/ld+json"])').count();
      await editor.reload();
      await editor.getByText('This was kept, and it is online.').waitFor();
      await editor.goto(`${base}/editor/?tab=Audit%20log`);
      await editor.getByText('Suggested change published').first().waitFor();
      await look(editor, 'log');
      return {
        tools, found: found.includes('/prices'), early: early.refused && early.text.startsWith('needs_person'), quiet: !before.includes('Workshops'),
        atOnce, wide, looked, heard, loaded: other.asked, between, unseen: unseen.startsWith('needs_person: Visitors do not see /workshops yet'), said: said.includes('/prices'), landed, shown, scripts, away: outside,
      };
    } finally {
      await other.stop();
    }
  }, ['--import-test-allow-loopback']);
}

/** Where changes need an approval, and for somebody without the design. Neither gets past its rule by way of an app. */
export function keepTheRules(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<void> = async () => {}) {
  return withSite(browser, bin, 'local-business', async (site) => {
    const { base, editor: owner, pages } = site;
    for (const page of pages) await call(owner, 'POST', `/api/editor/pages/${page.id}/publish`);
    await until(async () => (await live(base, '/prices/')).includes('€14'));
    const { sites } = await call<{ sites: { id: string }[] }>(owner, 'GET', '/api/editor/sites');
    await call(owner, 'PUT', `/api/editor/sites/${sites[0].id}/policy`, { requireApproval: true });
    const edda = await join(browser, site, 'editor', 'Edda Editor');
    try {
      await button(edda, 'I’ve saved my key').click();
      const { key } = await call<{ key: string }>(edda, 'POST', '/api/editor/connect/keys', { name: 'Claude', level: 'publish', days: 30 });
      const tool = (name: string, args?: Record<string, unknown>) => done(base, key, name, args);
      const design = await use(base, key, 'edit_site', { note: 'Another color', design: { 'color.accent': '#0c6b4d' } });
      const prices = await tool('read_content', { at: '/prices' });
      const note = 'Spring: new prices and another word in the menu';
      const change = /ch_\w+/.exec(await tool('edit_content', { note, rev: { '/prices': 1 }, edits: [{ at: `/prices#${refOf(prices, '€14')}`, do: 'set', value: '€16' }] }))![0];
      await tool('edit_site', { note, change, menu: [{ label: 'What it costs', to: '/prices' }, { label: 'Contact', to: '/contact' }] });

      await edda.goto(`${base}/editor/?change=${change}`);
      await edda.locator('.review ins').first().waitFor();
      const before = await edda.getByText('This site asks for approvals.').count();
      await look(edda, 'rules-review');
      await edda.getByRole('button', { name: /^Keep all(?!, \d)/ }).click();
      // Only the menu is in it, so nothing is said about the design. The page is named too.
      await edda.locator('.review-over').filter({ hasText: /The menu waits for an approval, and visitors see it after that\. “Prices” is in the draft now/ }).waitFor();
      await look(edda, 'rules-kept');
      const publish = await use(base, key, 'publish_change', { change });
      const waits = await live(base, '/prices/') + await live(base, '/');

      await owner.setViewportSize({ width: 1440, height: 1000 });
      await owner.goto(`${base}/editor/`);
      const row = owner.getByRole('listitem').filter({ hasText: 'Edda Editor asks if this may be done' });
      await row.getByText('Suggested by Claude').waitFor();
      await look(owner, 'rules-owner');
      await button(row, 'Review').or(row.getByRole('link', { name: /^Review/ })).click();
      const request = owner.getByRole('dialog', { name: 'Change the menu' });
      await look(owner, 'rules-request');
      await button(request, 'Approve and apply').click();
      await until(async () => (await live(base, '/')).includes('What it costs'));
      await edda.reload();
      await edda.locator('.review-over').filter({ hasText: 'The menu is online. “Prices” is in the draft now' }).waitFor();
      return {
        design: design.text.split(':')[0], before, publish: publish.text.split('.')[0],
        waits: waits.includes('€14') && !waits.includes('What it costs'), price: (await live(base, '/prices/')).includes('€14'),
      };
    } finally {
      await edda.context().close();
    }
  });
}
