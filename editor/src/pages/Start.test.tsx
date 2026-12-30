// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Start } from './Start';
import { goLabel, leftName, placeUrl, stateOf, stillMadeUp, type Left, type StartState } from './startLogic';

Element.prototype.scrollIntoView ??= () => {};
vi.mock('./Thumbnail', () => ({ Thumbnail: () => null }));

const left = (what: Left['what'], text: string, holds = true): Left => ({ what, text, pageId: 'c', nodeId: 'n', holds });
const PHONE = left('phone', '0555 0100');
const HOURS = left('hours', 'Every day');
const OURS = [left('text', 'A good haircut', false), left('picture', 'A salon', false)];
const page = (id: string, title: string, slug: string, ...rest: Left[]) => ({ id, title, slug, left: rest, held: false, leads: [] as string[] });
const START: StartState = {
  online: false,
  begun: false,
  facts: [{ what: 'hours', text: HOURS.text }, { what: 'phone', text: PHONE.text }],
  own: [],
  pages: [page('h', 'Rosa', '', PHONE, HOURS, ...OURS), page('p', 'Prices', 'prices', left('price', '$8'), left('price', '$9'), left('text', 'Haircut', false)), page('c', 'Contact', 'contact', PHONE)],
  map: true,
  mapOn: false,
  inEnglish: true,
  more: false,
  exampleItems: 0,
  filled: null,
};

/** What the server answers once these facts are stored. */
function stored(own: StartState['own'], mapOn = false): StartState {
  const gone = (one: { text: string }) => own.some(({ text }) => text === one.text);
  return {
    ...START, own, mapOn,
    facts: START.facts.filter((fact) => !gone(fact)),
    pages: START.pages.map((one) => ({ ...one, left: one.left.filter((row) => !gone(row)) })),
    filled: own.length ? { id: 'f', places: 2 } : null,
  };
}

let asked: [string, any][] = [];
let refuse: Record<string, unknown> | undefined;
let first = START;
const host = document.createElement('div');
const changed = vi.fn();

const show = async () => {
  await act(() => render(<Start siteId="s" url={null} changed={changed} />, host));
  await vi.waitFor(() => expect(host.querySelector('ul')).not.toBeNull());
  asked = [];
};
beforeEach(async () => {
  globalThis.__gesso!.permissions = ['edit', 'publish', 'manageAppearance'];
  refuse = undefined;
  first = START;
  let own: StartState['own'] = [];
  let map = false;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(init.body as string) : undefined;
    asked.push([`${init?.method ?? 'GET'} ${url.replace('/api/editor', '')}`, body]);
    if (refuse && init?.method === 'POST') return Response.json(refuse, { status: 422 });
    if (url.endsWith('/undo')) return Response.json({ ...stored(own = []), kept: 0 });
    map = body?.map ?? map;
    for (const { what, was, now } of body?.facts ?? []) own = [...own.filter(({ text }) => text !== was), ...(now ? [{ what, text: was, now }] : [])];
    return Response.json(url.endsWith('/facts') ? stored(own, map) : first);
  });
  document.body.append(host);
  await show();
});
afterEach(() => {
  render(null, host);
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

const go = () => host.querySelector<HTMLButtonElement>('.start-go button')!;
const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent!.trim() === text)!;
const click = (el: HTMLElement) => act(async () => el.click());
const field = (name: string) => document.getElementById([...host.querySelectorAll('label')].find((l) => l.textContent === name)!.getAttribute('for')!) as HTMLInputElement;
const type = (name: string, text: string) => act(() => {
  const input = field(name);
  input.focus();
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
const leave = () => act(async () => (document.activeElement as HTMLElement).blur());
const ticked = () => [...host.querySelectorAll<HTMLInputElement>('.start-pages [type=checkbox]')].map((box) => box.checked);

it('asks for the details first, and then says what is still suggested before it goes online', async () => {
  expect(ticked()).toEqual([false, false, false]);
  expect(go().textContent).toBe('Put in your phone number and opening hours first');
  await click(go());
  expect(document.activeElement).toBe(field('Phone'));
  expect(asked).toEqual([]);

  await type('Phone', '0912 345');
  expect(ticked()).toEqual([false, false, true]);
  await type('Opening hours', 'At night');
  // Prices that somebody made up stay behind, whatever the trade.
  expect(ticked()).toEqual([true, false, true]);
  expect(host.textContent).toContain('Still our suggestions: 1 text and 1 picture');
  // As many as the list below it has, what is made up first.
  expect(host.textContent).toContain('Still made up: 2 prices. Still our suggestions: 1 text');
  expect(host.textContent).toContain('Visitors will read our suggested words as yours.');
  expect(go().textContent).toBe('Put the home page and Contact online with our suggested words');
  expect(host.textContent).toContain('You can add Prices later.');
});

it('lets a page go that went online elsewhere, and nothing while somebody types', async () => {
  const again = () => act(() => render(<Start siteId="s" desk={{}} url={null} changed={changed} />, host));
  const names = () => [...host.querySelectorAll('.start-pages strong')].map((one) => one.textContent);
  await type('Phone', '0912');
  first = { ...START, begun: true, pages: START.pages.slice(0, 2) };
  await again();
  expect(asked).toEqual([]);
  expect(names()).toEqual(['Rosa', 'Prices', 'Contact']);
  await type('Phone', '');
  await leave();
  await again();
  await vi.waitFor(() => expect(names()).toEqual(['Rosa', 'Prices']));
  expect(asked).toEqual([['GET /sites/s/start', undefined]]);
  // Two pages can have one name in two languages.
  first = { ...first, pages: [START.pages[0], { ...START.pages[1], language: 'English' }, { ...START.pages[1], id: 'q', language: 'Deutsch' }] };
  await again();
  await vi.waitFor(() => expect(names()).toEqual(['Rosa', 'Prices (English)', 'Prices (Deutsch)']));
});

it('needs one press after the last field, which is stored first', async () => {
  await type('Phone', '0912 345');
  await leave();
  await type('Opening hours', ' At night ');
  await leave();
  await click(go());
  await vi.waitFor(() => expect(changed).toHaveBeenCalled());
  expect(asked).toEqual([
    ['POST /sites/s/start/facts', { facts: [{ what: 'phone', was: '0555 0100', now: '0912 345' }] }],
    ['POST /sites/s/start/facts', { facts: [{ what: 'hours', was: 'Every day', now: 'At night' }] }],
    ['POST /pages/h/publish', { with: ['c'], example: [{ text: 'A good haircut', what: 'text' }, { text: 'A salon', what: 'picture' }] }],
  ]);
});

/** Many a shop is open as the example says. */
it('takes the hours of the example for ones own once somebody types them', async () => {
  await type('Opening hours', 'Every day');
  await leave();
  expect(asked).toEqual([['POST /sites/s/start/facts', { facts: [{ what: 'hours', was: 'Every day', now: 'Every day' }] }]]);
  await type('Phone', PHONE.text);
  await leave();
  expect(asked).toHaveLength(1);
});

/** Whoever wants no number on the site empties the field, and the made-up one comes back. */
it('says at once that an emptied detail is made up again, and puts nothing online', async () => {
  await type('Phone', '0912 345');
  await type('Opening hours', 'At night');
  await leave();
  await vi.waitFor(() => expect(asked.length).toBe(2));
  expect(go().textContent).toBe('Put the home page and Contact online with our suggested words');
  await type('Phone', '');
  expect(ticked()).toEqual([false, false, false]);
  expect(go().textContent).toBe('Put in your phone number first');
  // A press leaves the field, too.
  await act(async () => { field('Phone').blur(); go().click(); });
  await vi.waitFor(() => expect(asked.at(-1)![1]).toEqual({ facts: [{ what: 'phone', was: '0555 0100', now: '' }] }));
  expect(document.activeElement).toBe(field('Phone'));
  expect(changed).not.toHaveBeenCalled();

  // The number of the example is nobody's own either.
  await type('Phone', ' 0555 0100 ');
  expect(go().textContent).toBe('Put in your phone number first');
  await click(go());
  expect(document.activeElement).toBe(field('Phone'));
  await leave();
  expect(asked.every(([, body]) => !body?.facts || body.facts[0].now !== '0555 0100')).toBe(true);
  expect(asked.some(([what]) => what.includes('/publish'))).toBe(false);

  // Whoever ticks a page all the same reads it on the button.
  await click(host.querySelector<HTMLInputElement>('.start-pages input')!);
  expect(go().textContent).toBe('Put the home page online with made-up details');
});

it('puts nothing online that another tab has taken back, and shows it', async () => {
  await type('Phone', '0912 345');
  await type('Opening hours', 'At night');
  await leave();
  await vi.waitFor(() => expect(asked.length).toBe(2));
  refuse = { error: 'example', id: 'h', message: '“Rosa” has “0555 0100” from the example again.' };
  await click(go());
  await vi.waitFor(() => expect(host.textContent).toContain('from the example again'));
  expect(changed).not.toHaveBeenCalled();
  expect(field('Phone').value).toBe('');
  expect(go().textContent).toBe('Put in your phone number and opening hours first');
});

it('answers the first press at once, and later ones not at all', async () => {
  await type('Phone', '0912 345');
  await type('Opening hours', 'At night');
  let answer = () => {};
  const quick = fetch;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url.endsWith('/facts')) await new Promise<void>((done) => (answer = done));
    return quick(url, init);
  });
  await act(async () => { (document.activeElement as HTMLElement).blur(); go().click(); go().click(); });
  expect(go().textContent).toBe('Working…');
  expect(go().disabled).toBe(true);
  await click(go());
  while (!changed.mock.calls.length) await act(async () => { answer(); await new Promise((done) => setTimeout(done)); });
  await act(async () => { await new Promise((done) => setTimeout(done, 20)); });
  expect(asked.filter(([what]) => what.includes('/publish'))).toHaveLength(1);
});

it('keeps a stored detail in its field, to correct, to empty and to take back', async () => {
  await type('Phone', '0912 345');
  await leave();
  await vi.waitFor(() => expect(host.querySelector('.start-label')!.textContent).toBe('PhoneSaved'));
  expect(field('Phone').value).toBe('0912 345');
  await type('Phone', '0912 346');
  await leave();
  await vi.waitFor(() => expect(asked.at(-1)![1]).toEqual({ facts: [{ what: 'phone', was: '0555 0100', now: '0912 346' }] }));
  await vi.waitFor(() => expect(host.textContent).toContain('Saved'));
  await type('Phone', '');
  await leave();
  await vi.waitFor(() => expect(asked.at(-1)![1].facts[0].now).toBe(''));
  await vi.waitFor(() => expect(button('Undo')).toBeUndefined());
  await type('Phone', '0912 345');
  await leave();
  await vi.waitFor(() => expect(button('Undo')).toBeTruthy());
  await click(button('Undo'));
  await vi.waitFor(() => expect(field('Phone').value).toBe(''));
  expect(asked.at(-1)).toEqual(['POST /sites/s/start/undo', { id: 'f' }]);
});

it('does not go online with a detail that was refused', async () => {
  await type('Opening hours', 'At night');
  await leave();
  refuse = { error: 'validation', message: 'Write a phone number.', field: 'facts.0' };
  await type('Phone', 'nothing');
  await leave();
  await vi.waitFor(() => expect(host.querySelector('form [role=alert]')).not.toBeNull());
  expect(field('Phone').getAttribute('aria-invalid')).toBe('true');
  expect(field('Phone').value).toBe('nothing');
  await click(go());
  await vi.waitFor(() => expect(asked.filter(([what]) => what.endsWith('/facts'))).toHaveLength(3));
  expect(asked.some(([what]) => what.endsWith('/publish'))).toBe(false);
});

it('names the page that cannot go online', async () => {
  await click(host.querySelectorAll<HTMLInputElement>('.start-pages [type=checkbox]')[2]);
  expect(go().textContent).toBe('Put Contact online with made-up details');
  refuse = { error: 'with', message: '“Contact” cannot be published yet.', id: 'c' };
  await click(go());
  await vi.waitFor(() => expect(host.querySelector('[role=alert]')).not.toBeNull());
  expect(host.querySelector('[role=alert] a')!.getAttribute('href')).toBe('?page=c');
  expect(changed).not.toHaveBeenCalled();
});

it('says whose work would go online unseen, and leaves that page out of the next try', async () => {
  render(null, host);
  first = { ...START, facts: [], pages: [page('h', 'Rosa', ''), page('c', 'Contact', 'contact')] };
  await show();
  await click(host.querySelectorAll<HTMLInputElement>('.start-pages [type=checkbox]')[1]);
  await click(host.querySelectorAll<HTMLInputElement>('.start-pages [type=checkbox]')[1]);
  expect(ticked()).toEqual([true, true]);
  const message = '“Contact” also holds changes by Ben that nobody has published. Look at them before it goes online.';
  refuse = { error: 'look_first', message, id: 'c', title: 'Contact', by: ['Ben'], plan: null };
  first = { ...first, pages: [first.pages[0], { ...first.pages[1], held: true }] };
  await click(go());
  await vi.waitFor(() => expect(host.querySelector('.start-step > [role=alert]')?.textContent).toContain('changes by Ben'));
  expect(host.querySelector('[role=alert] a')!.getAttribute('href')).toBe('?page=c');
  expect(changed).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(ticked()).toEqual([true, false]));
  refuse = undefined;
  await click(go());
  await vi.waitFor(() => expect(changed).toHaveBeenCalled());
  expect(asked.at(-1)).toEqual(['POST /pages/h/publish', { with: [], example: [] }]);
});

it('names the pages that a button leads to and nobody can open yet', async () => {
  render(null, host);
  const [home, ...others] = START.pages;
  first = { ...START, facts: [], pages: [{ ...home, left: [], leads: ['p', 'c'] }, ...others] };
  await show();
  expect(host.querySelector('.start-go')!.textContent).toContain('lead to Prices and Contact, which visitors cannot open yet.');
  await click(host.querySelectorAll<HTMLInputElement>('.start-pages [type=checkbox]')[1]);
  expect(host.querySelector('.start-go p')!.textContent).not.toContain('Prices');
});

it('does not tick what somebody else has changed, or words around every page of another trade', async () => {
  render(null, host);
  const footer: Left = { ...left('text', 'Good hair for every day.'), pageId: null };
  first = { ...START, facts: [], pages: [{ ...page('h', 'Rosa', ''), held: true }, page('c', 'Contact', 'contact', footer)] };
  await show();
  expect(ticked()).toEqual([false, false]);
  expect(host.textContent).toContain('changes by somebody else');
  // It is said once, with the way to change it.
  expect(host.textContent!.match(/On every page it says/g)).toHaveLength(1);
});

it('leads to every place that is still from the example', async () => {
  const details = host.querySelectorAll<HTMLDetailsElement>('.start-pages details')[1];
  const links = [...details.querySelectorAll('a')];
  expect(links.map((a) => [a.textContent, a.getAttribute('href')])).toEqual([['$8', '?page=c&block=n'], ['$9', '?page=c&block=n'], ['Haircut', '?page=c&block=n']]);
  expect(host.querySelector('.start-prices')!.getAttribute('href')).toBe('?page=c&block=n');
  expect(details.querySelector('summary')!.textContent).toBe('Read and change these texts: Prices');
  await act(async () => { details.open = true; details.dispatchEvent(new Event('toggle')); });
  expect(details.querySelector('summary')!.textContent).toBe('Hide them: Prices');

  expect(placeUrl({ ...PHONE, nodeId: null })).toBe('?page=c&google=1');
  expect(placeUrl({ ...PHONE, pageId: null })).toBe('?tab=Navigation');
  expect(stillMadeUp([PHONE, left('claim', 'a'), left('price', 'b'), left('text', 'd'), left('price', 'c'), left('picture', 'e')])).toBe('the phone number, 2 prices, 2 texts and 1 picture');
  expect(stateOf({ left: [left('text', 'Of another trade')] })).toBe('Still from the example: 1 text');
  expect(goLabel(['Home'], [])).toBe('Put Home online');
  expect(goLabel(['a', 'b', 'c', 'd'], [])).toBe('Put 4 pages online');
  expect(leftName(left('picture', 'A shop'))).toBe('Picture: A shop');
});

it('asks before visitors get a map from Google', async () => {
  render(null, host);
  first = { ...START, facts: [{ what: 'address', text: '12 Garden Street' }] };
  await show();
  expect(host.querySelector('.start-map')).toBeNull();
  await type('Address', '3 Mill Lane');
  const box = host.querySelector<HTMLInputElement>('.start-map input')!;
  expect(box.checked).toBe(false);
  await leave();
  await click(host.querySelector<HTMLInputElement>('.start-map input')!);
  await vi.waitFor(() => expect(asked.at(-1)![1]).toEqual({ map: true }));
});

it('leads to what is made up when no page can be ticked for anybody', async () => {
  render(null, host);
  first = { ...START, facts: [], pages: [page('h', 'Rosa', '', left('claim', 'We cook over a fire')), page('c', 'Contact', 'contact', left('text', 'Ours'))] };
  await show();
  expect(go().textContent).toBe('Choose a page');
  expect(host.querySelector('.start-go p')!.textContent).toBe('Read what is made up on a page, and tick it when it is right for you.');
  await click(go());
  expect(document.activeElement).toBe(host.querySelector('.start-pages input'));
  expect(host.querySelector('details')!.open).toBe(true);
  expect(asked).toEqual([]);
});

it('offers the home page and what it leads to once other pages are online', async () => {
  render(null, host);
  first = { ...START, begun: true, facts: [], pages: [{ ...page('h', 'Rosa', ''), leads: ['c'] }, page('c', 'Contact', 'contact'), page('o', 'An old idea', 'old')] };
  await show();
  expect(ticked()).toEqual([true, true, false]);
  expect(go().textContent).toBe('Put the home page and Contact online');
});

it('says that visitors see the site only when others can open it', async () => {
  const done = async (onlyHere: boolean) => {
    await act(() => render(<Start siteId="s" url="http://localhost:4747/" onlyHere={onlyHere} changed={changed} />, host));
    return host.textContent!;
  };
  expect(await done(false)).toContain('Your site is onlineVisitors can see it now.');
  const here = await done(true);
  expect(here).toContain('Your site is online on this computer');
  expect(here).not.toContain('Visitors can see it now');
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
  globalThis.__gesso!.permissions = ['publish', 'manageSettings'];
  const way = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Put your site on the internet')!;
  await act(async () => way.click());
  await vi.waitFor(() => expect(document.querySelector('dialog')).not.toBeNull());
  // Whoever has no server finds a way that needs none, before the one that does.
  const ways = [...document.querySelectorAll('dialog h3')].map((h) => h.textContent);
  expect(ways).toEqual(['Without a server', 'On a server']);
  const links = [...document.querySelectorAll<HTMLAnchorElement>('dialog a')].map((a) => a.getAttribute('href'));
  expect(links).toEqual(['?tab=Site%20settings&part=deploy', 'https://docs.gessocms.com/run/internet/']);
  expect(document.querySelector('dialog')!.textContent).toContain('Forms, counted visits and preview links do not work');
  await act(async () => document.querySelector<HTMLElement>('dialog .g-dialog__header button')!.click());
  expect(document.querySelector('dialog')).toBeNull();
});
