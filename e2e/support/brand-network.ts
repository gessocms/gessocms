// One head office and one location, two servers: what everybody does with them on their screens.
import type { Browser, Page } from 'playwright-core';
import { call, withSite, type Site } from './parity.ts';
import { button } from './screens.ts';
import { checkScreen } from './screen-check.ts';

type Shot = (page: Page, name: string) => Promise<unknown>;
type Node = { id: string; children: Node[] };

const LOCAL = ['--brand-local'];
const [VISIT, PLACE, OURS] = ['V', 'P', '0'].map((sign) => '01' + sign.repeat(24));
const text = (id: string, words: string) => ({ id, kind: 'text', props: { text: words }, children: [] });

/** Clicks and typing in the page between two moments. Counted by the page itself. */
async function counting(page: Page): Promise<() => Promise<number>> {
  await page.evaluate(() => {
    const at = window as unknown as { clicks: number };
    at.clicks = 0;
    document.addEventListener('click', (event) => { if (event.isTrusted) at.clicks++; }, true);
  });
  return () => page.evaluate(() => (window as unknown as { clicks: number }).clicks);
}

async function turnOn({ editor }: Site): Promise<string> {
  const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
  const site = `/api/editor/sites/${sites[0].id}`;
  for (const step of ['install', 'enable']) await call(editor, 'POST', `${site}/extensions/brand/${step}`, {});
  return site;
}

export function oneBrand(browser: Browser, bin: string, shot: Shot = async () => {}) {
  return withSite(browser, bin, 'blank', (head) => withSite(browser, bin, 'blank', async (home) => {
    const wrong: string[] = [];
    const look = async (page: Page, name: string) => {
      wrong.push(...(await page.evaluate(checkScreen, { headings: true })).map((problem) => `${name}: ${problem}`));
      await shot(page, name);
    };
    const screen = (site: Site, view = '') => site.editor.goto(`${site.base}/editor/?tab=Locations${view && `&view=${view}`}`);
    const shown = async (path: string, holds: (html: string) => boolean) => {
      for (let i = 0; i < 100; i++) {
        const html = await fetch(`${home.base}${path}`).then((r) => (r.ok ? r.text() : ''));
        if (holds(html)) return true;
        await new Promise((done) => setTimeout(done, 100));
      }
      return false;
    };
    const office = head.editor;
    const local = home.editor;

    // Off, there is nothing to see of it.
    await office.goto(`${head.base}/editor/?tab=Settings`);
    await office.locator('main h1, .g-tabs').first().waitFor();
    const before = await office.getByText('Locations', { exact: true }).count();
    const site = await turnOn(head);
    await turnOn(home);

    // What head office has: a page with a value of each location and a place, and two services.
    const { id: kind } = await call<{ id: string }>(office, 'POST', `${site}/collections`, { name: 'Services', slug: 'services', route: 'services' });
    const service = (title: string) => call<{ id: string }>(office, 'POST', `/api/editor/collections/${kind}/items`, { slug: title.toLowerCase(), data: { title } });
    const laser = await service('Laser');
    await service('Massage');
    const place = await call<{ id: string }>(office, 'POST', `${site}/parts`, { name: 'From this location' });
    const page = await call<{ id: string }>(office, 'POST', '/api/editor/pages', { title: 'Visit us', slug: 'visit' });
    const { root } = await call<{ root: Node }>(office, 'GET', `/api/editor/pages/${page.id}`);
    const change = (patch: unknown[]) => call(office, 'POST', `${site}/pages/${page.id}/changes`, { patch, keep: true });
    await change([
      { op: 'insert', parent: root.id, index: 0, node: text(VISIT, 'Visit us in {city}, call {phone}.') },
      { op: 'insert', parent: root.id, index: 1, node: { id: PLACE, kind: 'part', props: { part: place.id }, children: [] } },
    ]);

    await screen(head);
    await office.getByLabel('Name of the brand').waitFor();
    await look(office, 'start');
    await office.getByLabel('Name of the brand').fill('Glow');
    await button(office, 'Make this head office').click();
    await office.getByText('No locations yet').waitFor();
    await look(office, 'no locations');

    // A location, with an invitation that is shown once.
    await button(office, 'New location').click();
    const form = office.getByRole('dialog', { name: 'New location' });
    await form.getByLabel('Name', { exact: true }).fill('Austin');
    await form.getByLabel('Groups').fill('Texas');
    await form.getByLabel('{city}').fill('Austin');
    await look(office, 'new location');
    await button(form, 'Add location').click();
    const invitation = await office.getByLabel('Austin', { exact: true }).inputValue();
    await look(office, 'invitation');
    await button(office, 'I have it').click();

    // What it shares.
    await office.getByRole('link', { name: 'Shared', exact: true }).click();
    await button(office, 'Share something').click();
    const choose = office.getByRole('dialog', { name: 'Share something' });
    await choose.getByLabel('Visit us').check();
    await choose.getByLabel('Services').check();
    await choose.getByLabel('From this location').check();
    await look(office, 'share');
    await button(choose, 'Share').click();
    const place_ = office.getByRole('combobox', { name: 'What locations may do with From this location' });
    await place_.selectOption({ label: 'Filled in by each location' });
    await office.getByRole('listitem').filter({ hasText: 'Services' }).getByText('2 entries').waitFor();
    await look(office, 'shared');

    // The location connects.
    await screen(home);
    await local.getByLabel('A location').check();
    await local.getByLabel('Invitation from head office').fill(invitation);
    await look(local, 'connect');
    await button(local, 'Connect').click();
    await local.getByText('This website is a location of Glow.').waitFor();
    await look(local, 'connected');

    // A telephone number is missing. It is named, and filled in.
    await button(office, 'Send a change').first().click();
    await office.getByText('is empty there').waitFor();
    await look(office, 'missing');
    await screen(head);
    await button(office, 'Edit Austin').click();
    await office.getByRole('dialog', { name: 'Edit Austin' }).getByLabel('{phone}').fill('555 0100');
    await button(office.getByRole('dialog', { name: 'Edit Austin' }), 'Save').click();
    await office.getByRole('dialog').waitFor({ state: 'detached' });
    await button(office, 'Send a change').first().click();
    await office.getByText('See “Visit us” as it is in').waitFor();
    const missing = await office.getByText('is empty there').count();
    await button(office, 'Publish at 1 location').click();
    await office.getByText('Online at 1 of 1').waitFor();
    await look(office, 'changes');
    const first = await shown('/visit/', (html) => html.includes('Visit us in Austin, call 555 0100.'));

    // One more change, counted from the screen: nothing but two clicks, for one location or for hundreds.
    await change([{ op: 'set', id: VISIT, prop: 'text', value: 'Closed on Monday in {city}. {phone}' }]);
    await screen(head);
    await button(office, 'Send a change').waitFor();
    const clicks = await counting(office);
    await button(office, 'Send a change').click();
    await office.getByText('See “Visit us” as it is in').waitFor();
    await look(office, 'send');
    await button(office, 'Publish at 1 location').click();
    const counted = await clicks();
    const second = await shown('/visit/', (html) => html.includes('Closed on Monday in Austin.'));

    // The place of the location, filled there.
    await local.reload();
    await local.getByRole('heading', { name: 'Your own sections' }).waitFor();
    await look(local, 'location');
    const own = await call<{ root: Node }>(local, 'GET', `/api/editor/pages/${place.id}`);
    const homeSite = (await call<{ sites: { id: string }[] }>(local, 'GET', '/api/editor/sites')).sites[0].id;
    await call(local, 'POST', `/api/editor/sites/${homeSite}/pages/${place.id}/changes`, { keep: true, patch: [{ op: 'insert', parent: own.root.id, index: 0, node: text(OURS, 'Our team in Austin') }] });
    await call(local, 'POST', `/api/editor/pages/${place.id}/publish`);
    const ours = await shown('/visit/', (html) => html.includes('Our team in Austin'));
    // What is fixed says so, wherever somebody tries.
    const fixed = await call(local, 'POST', `/api/editor/sites/${homeSite}/pages/${page.id}/changes`, { keep: true, patch: [{ op: 'set', id: VISIT, prop: 'text', value: 'Mine' }] })
      .then(() => 'changed', (cause: Error) => cause.message);

    // The screens of a page and an entry say it as well, and nothing there can be typed.
    await local.goto(`${home.base}/editor/?page=${page.id}`);
    await local.getByRole('link', { name: 'Fixed by head office' }).waitFor();
    await look(local, 'fixed page');
    await local.goto(`${home.base}/editor/?item=${laser.id}`);
    await local.getByText('From head office.').waitFor();
    const typed = await local.getByRole('textbox', { name: 'Title' }).isEnabled();
    await look(local, 'fixed entry');
    await screen(home);

    // A service that Austin does not have, and asks for.
    await screen(head, 'services');
    await office.getByRole('checkbox', { name: 'Laser, Austin' }).uncheck();
    await look(office, 'services');
    await button(office, 'Save and publish').click();
    const off = await shown('/services/laser/', (html) => !html.includes('<h1'));
    await local.reload();
    await button(local, 'Switch on: Laser').click();
    await local.getByRole('dialog').getByLabel('Reason').fill('We have the machine now.');
    await look(local, 'ask');
    await button(local, 'Ask head office').click();
    await local.getByText('Waits for an answer').first().waitFor();
    await screen(head, 'services');
    await office.getByLabel(/Austin: Switch on Laser/).check();
    await look(office, 'requests');
    await button(office, 'Approve (1)').click();
    await office.getByText('Approved.').waitFor();
    await look(office, 'answered');
    const on = await shown('/services/laser/', (html) => html.includes('Laser') && !html.includes('http-equiv="refresh"'));

    // Back everywhere, and away.
    await screen(head, 'changes');
    const again = button(office, 'Take it back: Visit us');
    await again.focus();
    await office.keyboard.press('Enter');
    await look(office, 'take back');
    await office.keyboard.press('Escape');
    await office.getByRole('dialog').waitFor({ state: 'detached' });
    // The keyboard is back where it was, and comes to the end of the window by itself.
    const keys = await again.evaluate((one) => one === document.activeElement);
    await office.keyboard.press('Enter');
    const last = button(office.getByRole('dialog'), 'Take it back');
    // It says first whether something disappears with it.
    await office.getByRole('dialog').getByText('What was there before comes back').waitFor();
    for (let i = 0; i < 5 && !(await last.evaluate((one) => one === document.activeElement)); i++) await office.keyboard.press('Tab');
    await office.keyboard.press('Enter');
    const back = await shown('/visit/', (html) => html.includes('Visit us in Austin') && html.includes('Our team in Austin'));
    await local.reload();
    await button(local, 'Leave this brand').click();
    await look(local, 'leave');
    await button(local, 'Leave').click();
    await local.getByLabel('Head office').waitFor();
    await call(local, 'POST', `/api/editor/sites/${homeSite}/pages/${page.id}/changes`, { keep: true, patch: [{ op: 'set', id: VISIT, prop: 'text', value: 'On our own' }] });
    await call(local, 'POST', `/api/editor/pages/${page.id}/publish`);
    const alone = await shown('/visit/', (html) => html.includes('On our own') && html.includes('Our team in Austin'));
    await screen(head);
    await office.getByText('Left', { exact: true }).waitFor();
    await look(office, 'left');
    return { wrong, before, missing, first, counted, second, ours, fixed, typed, off, on, keys, back, alone };
  }, LOCAL), LOCAL);
}
