// @vitest-environment jsdom
import { render, type ComponentChild } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { brand, type Change, type HomeState } from './api';
import { Changes } from './Changes';
import { Home } from './Home';
import { Send } from './Send';
import { SharedList } from './Shared';

let box: HTMLElement;
let sent: [string, unknown][];
let answer: (call: string, body: unknown) => Response | object | undefined;
const api = brand('s');

Element.prototype.scrollIntoView ??= () => {};

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  sent = [];
  box = document.body.appendChild(document.createElement('div'));
  vi.stubGlobal('fetch', async (url: string, { method = 'GET', body }: RequestInit = {}) => {
    const call = `${method} ${url.replace(/.*\/sites\/s\/brand/, '')}`;
    const said = body ? JSON.parse(String(body)) : undefined;
    if (method !== 'GET') sent.push([call, said]);
    const found = answer(call, said) ?? {};
    return found instanceof Response ? found : Response.json(found);
  });
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const show = (what: ComponentChild) => act(() => render(what, box));
const button = (label: string) => [...document.querySelectorAll('button')].find((one) => one.textContent === label);
const press = async (label: string) => {
  await vi.waitFor(() => expect(button(label)?.disabled).toBe(false));
  await act(() => button(label)!.click());
};
const refused = (body: object) => Response.json(body, { status: 409 });
const thing = { id: 'p', kind: 'page', title: 'Prices', sharing: 'free', rules: {}, state: 'changed', own: ['Austin'] };
const place = { id: 'l', name: 'Austin', groups: [], values: {}, state: 'joined', zone: 'UTC' };
const change = { id: 'c', title: 'New prices', createdAt: 1, by: 'Ada', starts: null, ends: null, takenBackAt: null, all: true, count: 2, live: 2, open: [] } as unknown as Change;

it('names what would go out with a change, and sends what was shown', async () => {
  let seen = 'one';
  let refuse = true;
  answer = (call) => {
    if (call === 'GET /shared') return { shared: [thing], others: [] };
    if (call === 'GET /locations') return { locations: [place], groups: [] };
    if (call === 'POST /changes/check') return {
      things: [{ ...thing, along: false, by: ['Ben'], seen }], count: 1, unknown: [],
      locations: [{ id: 'l', name: 'Austin', state: 'joined', missing: [], own: [], places: [], silent: false }],
      samples: [{ id: 'p', title: 'Prices', text: 'From 20 dollars' }],
      links: [{ id: 'p', title: 'Prices', text: 'Call {phone}', href: 'tel:05550100' }],
    };
    if (call === 'POST /changes' && refuse) { refuse = false; seen = 'two'; return refused({ error: 'moved', message: 'It has changed.' }); }
  };
  const done = vi.fn();
  await show(<Send api={api} back={() => {}} sent={done} />);
  await vi.waitFor(() => expect(box.textContent).toContain('Not published by others'));
  for (const text of ['Prices: Ben', '“From 20 dollars”', 'tel:05550100', 'tel:{phone}']) expect(box.textContent).toContain(text);
  const send = async () => act(async () => void box.querySelector('form')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })));
  await send();
  expect(done).not.toHaveBeenCalled();
  // It looks once more, and the next time what is there now goes out.
  await vi.waitFor(() => expect(sent.filter(([call]) => call === 'POST /changes/check')).toHaveLength(2));
  await act(async () => { await new Promise((later) => setTimeout(later)); });
  await send();
  expect(sent.filter(([call]) => call === 'POST /changes').map(([, body]) => (body as { seen: object }).seen)).toEqual([{ p: 'one' }, { p: 'two' }]);
  await vi.waitFor(() => expect(done).toHaveBeenCalled());
});

it('asks what becomes of the words of locations, and names whose stay', async () => {
  answer = (call, body) => {
    if (call === 'GET /shared') return { shared: [thing], others: [] };
    if (call === 'PUT /shared/p' && !(body as { own?: string }).own) return refused({ error: 'own_words', names: ['Austin'], message: 'Some locations wrote something of their own in “Prices”: Austin.' });
  };
  await show(<SharedList api={api} send={() => {}} />);
  await vi.waitFor(() => expect(box.querySelector('select')).toBeTruthy());
  await act(() => {
    const select = box.querySelector('select')!;
    select.value = 'fixed';
    select.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await vi.waitFor(() => expect(document.body.textContent).toContain('wrote something of their own in “Prices”: Austin.'));
  await press('Keep what is there');
  expect(sent.at(-1)).toEqual(['PUT /shared/p', { kind: 'page', sharing: 'fixed', rules: {}, own: 'keep' }]);
  await press('Stop sharing');
  expect(document.body.textContent).toContain('Austin has a version of its own.');
});

it('says what disappears before a change is taken back, and can bring it back', async () => {
  let taken = false;
  answer = (call) => {
    if (call === 'GET /changes') return { changes: [{ ...change, takenBackAt: taken ? 5 : null }] };
    if (call === 'GET /changes/c/back') return { goes: [{ id: 'p', kind: 'page', title: 'Prices', count: 2 }] };
    if (call === 'POST /changes/c/back') taken = true;
  };
  await show(<Changes api={api} />);
  await press('Take it back');
  await vi.waitFor(() => expect(document.body.textContent).toContain('1 thing was not there before this change.'));
  await press('Take it off the websites');
  expect(sent).toEqual([['POST /changes/c/back', { goes: 1 }]]);
  await press('Put it online again');
  expect(sent.at(-1)![0]).toBe('POST /changes/c/again');
});

it('lets a location take over the version of head office of anything', async () => {
  const one = { id: 'f', kind: 'form', title: 'Ask us', sharing: 'fixed', own: false, trouble: 'This website has another version of it from before.' };
  const home = { name: 'Austin', connected: false, things: [one], services: [], requests: [], trusted: false, first: false } as unknown as HomeState;
  answer = () => ({});
  await show(<Home api={api} home={home} manages={false} reload={() => {}} />);
  await press('Use the one of head office');
  expect(sent).toEqual([['POST /home/things/f', { to: 'theirs' }]]);
});
