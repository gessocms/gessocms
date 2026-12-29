// Head office of a chain and one of its shops, each at their own screen, and what a visitor of a shop reads.
import type { Browser, Page } from 'playwright-core';
import { cutOff } from './languages.ts';
import { call, withSite, type Site } from './parity.ts';
import { checkScreen } from './screen-check.ts';

interface Overview {
  collection: { id: string; template: string };
  rows: { id: string; name: string; state: string }[];
}

/** The starter for a chain with everything of it online. */
export async function openChain({ editor, pages }: Site) {
  const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
  const site = `/api/editor/sites/${sites[0]!.id}`;
  const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', site + '/collections');
  for (const { id, slug } of collections) {
    const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `${site}/items?collection=${slug}&limit=50`);
    if (items.length) await call(editor, 'POST', `/api/editor/collections/${id}/items/bulk`, { action: 'publish', ids: items.map((item) => item.id) });
  }
  for (const page of pages) await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`);
  return call<Overview>(editor, 'GET', site + '/locations');
}

const button = (page: Page, name: string | RegExp) => page.getByRole('button', { name, exact: true }).first();

/** Waits until a visitor reads a text at an address, or no longer reads it. */
export async function reads({ base, visitor }: Site, path: string, text: string, there = true): Promise<boolean> {
  for (let i = 0; i < 100; i++) {
    const answer = await visitor.request.get(base + path);
    if (answer.ok() && (await answer.text()).includes(text) === there) return true;
    await visitor.waitForTimeout(100);
  }
  return false;
}

/** Changes the price of a service for every shop, looks at real pages before, and takes it back. Then a few of them get a phone number from a spreadsheet, and one tries a new layout. */
export function changeForMany(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'chain', async (site) => {
    const { base, editor } = site;
    const errors: string[] = [];
    editor.on('pageerror', (error) => errors.push(error.message));
    const all = await openChain(site);
    const pages = ['/locations/sand-gate/', '/locations/harbour-street/'];
    const everywhere = async (text: string, there = true) => (await Promise.all(pages.map((path) => reads(site, path, text, there)))).every(Boolean);

    let steps = 0;
    await editor.goto(`${base}/editor/?tab=Locations`);
    const dialog = editor.getByRole('dialog');
    await button(editor, 'Change for many').click(); steps++;
    await dialog.getByLabel('What changes?').selectOption('price'); steps++;
    await dialog.getByLabel('Service').selectOption({ label: await dialog.getByRole('option', { name: /^Yearly check/ }).innerText() }); steps++;
    await dialog.getByLabel('New price').fill('from €987'); steps++;
    await dialog.getByRole('button', { name: 'See what changes' }).click(); steps++;
    const before = editor.frameLocator('.shown-page').getByText('from €987').first();
    await before.waitFor();
    const real = await dialog.getByRole('group', { name: 'How it looks at' }).getByRole('button').count();
    const early = !(await everywhere('from €987', false));
    await dialog.getByRole('button', { name: `Publish at ${all.rows.length} locations` }).click(); steps++;
    const online = await everywhere('from €987');
    await button(editor, 'Take it back').click();
    const back = await everywhere('from €987', false);

    // The table: one phone number, brought back as a file.
    const shop = all.rows.find(({ name }) => name === 'Sand Gate')!;
    const { slug } = await call<{ slug: string }>(editor, 'GET', `/api/editor/items/${shop.id}`);
    await editor.goto(`${base}/editor/?tab=Locations`);
    await button(editor, 'All facts as a table').click();
    await dialog.locator('input[type=file]').setInputFiles({ name: 'shops.csv', mimeType: 'text/csv', buffer: Buffer.from(`address,phone\n${slug},0555 987 654\n`) });
    await dialog.getByText('This changes 1 locations and adds 0.').waitFor();
    await dialog.getByRole('button', { name: 'Save as drafts' }).click();
    await dialog.waitFor({ state: 'detached' });
    const draft = !(await reads(site, pages[0]!, '0555 987 654', false));
    await editor.getByRole('checkbox', { name: 'Pick Sand Gate' }).click();
    await editor.getByRole('region', { name: /selected|chosen/i }).or(editor.locator('.bulk-bar, .bulk')).getByRole('button', { name: 'Publish' }).first().click();
    const sure = dialog.getByRole('button', { name: /Publish/ });
    if (await sure.first().waitFor({ timeout: 3000 }).then(() => true, () => false)) await sure.first().click();
    const phone = await reads(site, pages[0]!, '0555 987 654');

    // The new layout at one of them only.
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const layout = all.collection.template;
    const { root } = await call<{ root: { id: string } }>(editor, 'GET', `/api/editor/pages/${layout}`);
    const node = { id: '01J00000000000000000000CA1', kind: 'heading', props: { level: 2, text: 'A new layout' }, style: {}, children: [] };
    await call(editor, 'POST', `/api/editor/sites/${sites[0]!.id}/pages/${layout}/changes`, { keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node }] });
    await editor.goto(`${base}/editor/?tab=Locations&view=changes`);
    await button(editor, 'Try the new layout at a few').click();
    await dialog.getByRole('checkbox', { name: 'Sand Gate' }).click();
    await dialog.getByRole('button', { name: 'Publish at 1 location' }).click();
    const tried = [await reads(site, pages[0]!, 'A new layout'), await reads(site, pages[1]!, 'A new layout', false)];
    await button(editor, 'End the trial').click();
    const ended = await reads(site, pages[0]!, 'A new layout', false);
    return { steps, real, early, online, back, draft, phone, tried, ended, errors };
  });
}

/** Somebody who works for one shop does it on a phone: writes a notice of their own, and asks for a service, which head office approves. */
export function workForOne(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'chain', async (site) => {
    const { base, editor } = site;
    const all = await openChain(site);
    const shop = all.rows.find(({ name }) => name === 'Harbour Street')!;
    await call(editor, 'POST', '/api/auth/roles', { name: 'Shop', holds: ['edit', 'publish'], reach: 'person' });
    await editor.goto(`${base}/editor/?tab=Team`);
    await editor.getByLabel('Invite role').selectOption({ label: 'Shop · A part of the site' });
    await button(editor, 'Create invite link').click();
    const where = editor.getByRole('dialog', { name: 'Where they work' });
    await where.getByRole('searchbox').fill(shop.name);
    await where.getByRole('button', { name: new RegExp(`: ${shop.name}$`) }).first().click();
    await button(where, 'Save').click();
    const link = editor.locator('.invite-box input[readonly]');
    await link.waitFor();
    const token = /invite=([^&]+)/.exec(await link.inputValue())![1]!;
    const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
    try {
      await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
      const phone = await context.newPage();
      const errors: string[] = [];
      phone.on('pageerror', (error) => errors.push(error.message));
      await phone.goto(`${base}/editor/`);
      await call(phone, 'POST', '/api/auth/invite/accept', { token, name: 'Ann', email: 'ann@gesso.test', password: 'e2e-shop-password' });
      await phone.goto(`${base}/editor/?tab=Locations`);
      await phone.getByRole('heading', { level: 1, name: 'Harbour Street' }).waitFor();
      const others = await phone.getByText('Sand Gate').count();
      const cut = await phone.evaluate(cutOff);

      await button(phone, 'Add a section').click();
      const dialog = phone.getByRole('dialog');
      const own = phone.locator('.loc-section');
      await own.getByLabel('Kind of section').selectOption({ label: 'Notice' });
      await own.getByRole('textbox', { name: 'Text', exact: true }).fill('Closed for the street party on Sunday');
      await phone.locator('[data-state=saved]').first().waitFor();
      await button(phone, 'Publish').click();
      const notice = await reads(site, '/locations/harbour-street/', 'Closed for the street party on Sunday');
      const alone = await reads(site, '/locations/sand-gate/', 'Closed for the street party on Sunday', false);

      const service = 'Bikes for a day';
      const offered = await reads(site, '/locations/harbour-street/', service, true);
      await phone.getByRole('switch', { name: new RegExp(service) }).click();
      await dialog.getByLabel('Why?').fill('Our bikes are at another shop this month.');
      await dialog.getByRole('button', { name: 'Ask head office' }).click();
      await phone.getByText('Waits for head office').first().waitFor();
      const waits = await reads(site, '/locations/harbour-street/', service, offered);

      await editor.goto(`${base}/editor/`);
      await editor.getByRole('link', { name: /Harbour Street/ }).first().click();
      await button(editor, 'Approve').click();
      const approved = await reads(site, '/locations/harbour-street/', service, !offered);
      return { others, cut, notice, alone, waits, approved, errors };
    } finally {
      await context.close();
    }
  });
}

/** The screens of head office and of one location in all languages, on a phone and on a computer: texts that do not fit. */
export function chainInLanguages(browser: Browser, bin: string): Promise<string[]> {
  return withSite(browser, bin, 'chain', async (site) => {
    const { base, editor } = site;
    const all = await openChain(site);
    const found = new Set<string>();
    const places = ['?tab=Locations', '?tab=Locations&view=changes', '?tab=Locations&view=services', '?tab=Locations&view=added', `?item=${all.rows[0]!.id}`];
    for (const language of ['en', 'pt-BR', 'es']) {
      await editor.context().addCookies([{ name: 'gesso_language', value: language, domain: 'localhost', path: '/editor' }]);
      for (const place of places) {
        for (const width of [390, 1440]) {
          await editor.setViewportSize({ width, height: 900 });
          await editor.goto(`${base}/editor/${place}`);
          await editor.locator('h1').first().waitFor();
          await editor.waitForLoadState('networkidle');
          for (const problem of await editor.evaluate(cutOff)) found.add(`${language}, ${place}, ${width} px: ${problem}`);
        }
        if (language !== 'en') continue;
        for (const colorScheme of ['dark', 'light'] as const) {
          await editor.emulateMedia({ colorScheme });
          // Buttons take a moment to change their color.
          await editor.waitForTimeout(300);
          for (const problem of await editor.evaluate(checkScreen, { headings: true })) found.add(`${place}, ${colorScheme}: ${problem}`);
        }
      }
    }
    return [...found];
  });
}

/** A visitor looks for a shop by its town, by a postcode nearby, and by something that is nowhere. The box is there before the script is. */
export function findShop(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'chain', async (site) => {
    const { base, visitor } = site;
    await openChain(site);
    await reads(site, '/locations/', 'Harbour Street');
    const plain = await (await visitor.request.get(`${base}/locations/`)).text();
    await visitor.goto(`${base}/locations/`);
    const box = visitor.getByRole('searchbox');
    const names = visitor.locator('.x-finder li a:first-of-type');
    const all = await names.count();
    const look = async (text: string) => {
      await box.fill(text);
      await visitor.waitForTimeout(400);
      return names.allInnerTexts();
    };
    const town = await look('saltby');
    const none = await look('zzzz');
    const said = await visitor.locator('.x-finder [role=status]').isVisible();
    return { box: plain.includes('<input class="x-box"'), all, town, none, said, again: (await look('')).length };
  });
}
