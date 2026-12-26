// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Field } from '../collections/model';
import { ChangeForm } from './ChangeForm';
import { has, inWords, offers, type NewChange, type Offers, type Overview, type Row, type Where } from './model';

vi.mock('../state/role', async (real) => ({ ...(await real<object>()), can: () => true }));

const STATES = ['region:texas', 'region:maine'];
const rows = (count: number): Row[] => Array.from({ length: count }, (_, n) => ({
  id: 'l' + n, name: 'Shop ' + n, address: '', town: '', path: null, groups: [STATES[n % 2]!], state: 'live', own: 0, added: 0, pages: 0,
}));
const chain = (count: number): Overview => ({
  on: true, head: true, collection: { id: 'c', name: 'Shops', template: null },
  fields: [{ id: 'f', key: 'phone', name: 'Phone', type: 'text', required: false, help: '', options: {} } as unknown as Field],
  rules: { ask: true, own_services: false, own_pages: true, own_prices: true }, lists: [],
  groups: STATES.map((id) => ({ id, name: id.slice(7), count: Math.floor(count / 2) })), rows: rows(count), own_in: {}, requests: 0, trial: null,
});
let box: HTMLElement;
let sent: [string, NewChange][];
let steps: number;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  HTMLElement.prototype.showPopover ??= () => {};
  sent = [];
  steps = 0;
  box = document.body.appendChild(document.createElement('div'));
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const button = (label: string | RegExp) => [...document.querySelectorAll('button')].find((one) => (typeof label === 'string' ? one.textContent === label : label.test(one.textContent ?? '')));
const press = async (label: string | RegExp) => {
  steps++;
  await vi.waitFor(() => expect(button(label)?.disabled).toBe(false));
  await act(() => button(label)!.click());
};

async function change(count: number, more: Partial<Record<'own_count', number>> = {}): Promise<number> {
  const all = chain(count);
  const done = vi.fn();
  vi.stubGlobal('fetch', async (url: string, { method, body }: RequestInit = {}) => {
    if (method !== 'POST') return Response.json(url.endsWith('/services') ? { entries: [], offers: {} } : { places: [] });
    sent.push([url.replace(/.*\/locations/, ''), JSON.parse(String(body)) as NewChange]);
    return url.endsWith('/check')
      ? Response.json({ of: count, names: all.rows.slice(0, 100).map(({ name }) => name), own: [], own_count: 0, keeps: true, show: all.rows.slice(0, 3).map(({ id, name }) => ({ id, name })), ...more })
      : Response.json({ change: { id: 'x' } }, { status: 201 });
  });
  await act(() => render(<ChangeForm siteId="s" all={all} close={() => {}} done={done} />, box));
  const input = await vi.waitFor(() => [...document.querySelectorAll('dialog input')].find((one) => (one as HTMLInputElement).type === 'text') as HTMLInputElement);
  steps++;
  await act(() => { input.value = '0555 1'; input.dispatchEvent(new Event('input', { bubbles: true })); });
  await press('See what changes');
  await vi.waitFor(() => expect(document.querySelector('.loc-look')).not.toBeNull());
  if (more.own_count) return steps;
  await press(new RegExp(`^Publish at ${count} location`));
  await vi.waitFor(() => expect(done).toHaveBeenCalled());
  expect(sent.map(([to]) => to)).toEqual(['/changes/check', '/changes']);
  expect(sent[1]![1]).toMatchObject({ act: { does: 'field', field: 'phone', value: '0555 1', mode: 'keep' }, where: { how: 'all' } });
  return steps;
}

it('takes the same steps for one location and for three hundred', async () => {
  const one = await change(1);
  render(null, box);
  sent = [];
  steps = 0;
  expect(await change(300)).toBe(one);
  expect(one).toBe(3);
});

it('shows three real pages before, and keeps what locations wrote unless somebody says otherwise', async () => {
  await change(8, { own_count: 7 });
  expect(document.querySelector('.loc-look')!.textContent).toContain('7 of them have a value of their own.');
  const frame = () => document.querySelector('iframe')!;
  expect(frame().getAttribute('src')).toBe('/api/editor/sites/s/locations/changes/look/l0');
  expect(frame().getAttribute('sandbox')).toBe('');
  await press('Shop 2');
  expect(frame().getAttribute('src')).toBe('/api/editor/sites/s/locations/changes/look/l2');
  const theirs = [...document.querySelectorAll<HTMLInputElement>('.loc-modes input')];
  expect(theirs.map(({ checked }) => checked)).toEqual([true, false]);
  await act(() => theirs[1]!.click());
  // The pages have to show what is chosen now.
  await vi.waitFor(() => expect(sent.at(-1)![1].act).toMatchObject({ mode: 'replace' }));
});

it('says like the server which locations something is for', () => {
  const [texas, maine] = rows(2) as [Row, Row];
  const but: Where = { how: 'except', groups: ['region:texas'] };
  expect([has(but, texas), has(but, maine)]).toEqual([false, true]);
  expect(has({ how: 'only', places: ['l0'] }, texas)).toBe(true);
  const all = chain(2);
  expect(inWords(but, all.groups, all.rows)).toBe('All locations except texas');
  const entry = { id: 'e', owner: null, where: but } as unknown as Offers['entries'][number];
  const said = { entries: [entry], offers: { l0: { e: { offered: true, from_day: '2027-02-01' } } } } as unknown as Offers;
  expect([offers(said, entry, texas, '2027-01-31'), offers(said, entry, texas, '2027-02-01')]).toEqual([false, true]);
});
