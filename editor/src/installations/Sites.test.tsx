// @vitest-environment jsdom
import { render, type ComponentChild } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Visit, VISIT } from '../connect/Visit';
import { few, wayIn } from './api';
import { Sites } from './Sites';

let box: HTMLElement;
let sent: [string, unknown][];
let answer: (call: string) => Response | object;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  sent = [];
  box = document.body.appendChild(document.createElement('div'));
  vi.stubGlobal('fetch', async (url: string, { method = 'GET', body }: RequestInit = {}) => {
    const call = `${method} ${url.replace('/api/editor', '')}`;
    if (method !== 'GET') sent.push([call, body ? JSON.parse(String(body)) : undefined]);
    const found = answer(call);
    return found instanceof Response ? found : Response.json(found);
  });
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const show = (what: ComponentChild) => act(() => render(what, box));
const find = (label: string) => [...box.querySelectorAll('button, a')].find((one) => (one.getAttribute('aria-label') ?? one.textContent) === label) as HTMLElement;
const press = async (label: string) => {
  await vi.waitFor(() => expect(find(label)).toBeTruthy());
  await act(() => find(label).click());
};

const bakery = { id: 'b', name: 'Bakery', url: 'https://cms.bakery.example', asks: true, signIn: true, signInOn: true, people: ['ada'] };
const team = [{ id: 'ada', name: 'Ada' }, { id: 'bo', name: 'Bo' }];

it('shows how each site is and leads there', async () => {
  answer = (call) => call.endsWith('/state')
    ? { version: '1.2.0', own: '1.3.0', publish: 'failed', publishedAt: 1_700_000_000_000, backupAt: null, waiting: 3 }
    : { installations: [bakery, { ...bakery, id: 'c', name: 'Cafe', url: 'https://cms.cafe.example', asks: false, signIn: false }], manages: false };
  show(<Sites />);
  await vi.waitFor(() => expect(box.textContent).toContain('1.3.0 here'));
  for (const said of ['Publishing failed', 'None made there', 'Without an API key, this is only a link.']) expect(box.textContent).toContain(said);
  expect(find('Open Bakery, opens in a new tab').getAttribute('href')).toBe('https://cms.bakery.example/editor/?sso=go');
  expect(find('Open Cafe, opens in a new tab').getAttribute('href')).toBe('https://cms.cafe.example/editor/');
  expect(find('Manage Bakery')).toBeUndefined();
  expect(find('Add a site')).toBeUndefined();
});

it('says why a site does not answer, and asks again', async () => {
  let silent = true;
  answer = (call) => !call.endsWith('/state') ? { installations: [bakery], manages: false }
    : silent ? { problem: 'It did not answer in time.' } : { version: '1', own: '1', publish: 'ok', publishedAt: null, backupAt: null, waiting: 0 };
  show(<Sites />);
  await vi.waitFor(() => expect(box.querySelector('[role=alert]')?.textContent).toContain('It did not answer in time.'));
  silent = false;
  await press('Try again');
  await vi.waitFor(() => expect(box.textContent).toContain('Nothing yet'));
});

it('changes who sees a site, and shows a new secret once', async () => {
  answer = (call) => call.endsWith('/sign-in') ? { issuer: 'https://agency.example/api/auth/oidc', clientId: 'b', secret: 'only-now' }
    : call.startsWith('PATCH') ? new Response(null, { status: 204 })
      : call.endsWith('/state') ? { problem: 'x' } : { installations: [{ ...bakery, signInOn: false }], manages: true, team };
  show(<Sites />);
  await press('Manage Bakery');
  await act(() => (box.querySelectorAll('.sites-people input')[1] as HTMLElement).click());
  await press('Save');
  expect(sent[0]).toEqual(['PATCH /installations/b', { name: 'Bakery', people: ['ada', 'bo'] }]);
  await press('Turn on one sign-in');
  const values = () => [...box.querySelectorAll<HTMLInputElement>('.settings-secret input')].map((one) => one.value);
  await vi.waitFor(() => expect(values()).toEqual(['https://agency.example/api/auth/oidc', 'b', 'only-now']));
  await press('I have saved them there');
  expect(values()).toEqual([]);
});

it('asks a few at a time and goes on after one that failed', async () => {
  const turn = few(2);
  let now = 0;
  let most = 0;
  const { signal } = new AbortController();
  const done = await Promise.allSettled([1, 2, 3, 4, 5].map((n) => turn(async () => {
    most = Math.max(most, ++now);
    await new Promise((go) => setTimeout(go));
    now--;
    if (n === 2) throw new Error('no');
    return n;
  }, signal)));
  expect(most).toBe(2);
  expect(done.map(({ status }) => status)).toEqual(['fulfilled', 'rejected', 'fulfilled', 'fulfilled', 'fulfilled']);
  expect(wayIn({ url: 'https://a.example', signIn: false })).toBe('https://a.example/editor/');
});

it('goes back with the answer, or says why there is none', async () => {
  const replace = vi.fn();
  vi.stubGlobal('location', { replace });
  answer = () => ({ to: 'https://cms.bakery.example/api/auth/sso/callback?code=x' });
  show(<Visit query={`${VISIT}client_id=b`} />);
  await vi.waitFor(() => expect(replace).toHaveBeenCalledWith('https://cms.bakery.example/api/auth/sso/callback?code=x'));
  expect(sent[0]).toEqual(['POST /connect/visit', { query: 'visit&client_id=b' }]);
  answer = () => Response.json({ error: 'not_connectable', message: 'You are not among the people who may sign in there. Ask an owner of this site.' }, { status: 422 });
  show(<Visit query={`${VISIT}client_id=c`} />);
  await vi.waitFor(() => expect(box.querySelector('[role=alert]')?.textContent).toContain('You are not among'));
  expect(replace).toHaveBeenCalledTimes(1);
});
