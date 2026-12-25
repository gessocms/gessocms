// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { NEW } from '../state/standing';
import { ReleaseScreen } from './Release';
import type { Release } from './releases';

const entry = (id: string, more: object = {}) => ({ id: 'e' + id, kind: 'page', targetId: id, title: id, seen: 's' + id, gone: false, settled: false, standing: NEW, needsApproval: false, waiting: [], allowed: true, ...more });
const release = (more: object = {}): Release => ({
  id: 'r', siteId: 's', name: 'Spring', note: '', state: 'open', review: 'none', reviewNote: '', reason: null, publishAt: null, publishedAt: null,
  entries: [entry('one'), entry('two')], submittedBy: null, reviewedBy: null, plannedBy: null, publishedBy: null, asked: [], dueOn: null, canAsk: [{ id: 'u', name: 'Cem' }], moved: false, conflict: null,
  can: { edit: true, submit: true, approve: false, requestChanges: false, publish: true, putBack: false, bypass: true }, ...more,
} as unknown as Release);

let answer: (url: string, body: unknown) => Response;
let asked: [string, unknown][] = [];
const host = document.createElement('div');
const settle = () => act(async () => { for (let i = 0; i < 5; i++) await new Promise((done) => setTimeout(done)); });
const button = (name: string) => [...host.querySelectorAll('button')].find((el) => el.textContent === name);
const press = async (name: string) => {
  await act(() => button(name)!.click());
  await settle();
};
const type = (field: HTMLInputElement | HTMLTextAreaElement, value: string) => act(() => {
  field.value = value;
  field.dispatchEvent(new InputEvent('input', { bubbles: true }));
});
const show = async (first: Release) => {
  answer = () => Response.json(first);
  await act(() => render(<ReleaseScreen siteId="s" id="r" />, host));
  await settle();
};

beforeEach(() => {
  Element.prototype.scrollIntoView ??= () => {};
  document.body.append(host);
  globalThis.__gesso!.permissions = ['edit', 'publish', 'approve'];
  asked = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const body = init?.body ? JSON.parse(init.body as string) : undefined;
    if (init?.method && init.method !== 'GET') asked.push([`${init.method} ${url}`, body]);
    if (url.endsWith('/sites')) return Response.json({ sites: [{ timeZone: 'UTC' }] });
    return answer(url, body);
  });
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

it('publishes all of it, and names what was on the screen', async () => {
  await show(release());
  answer = () => Response.json(release({ state: 'published', publishedAt: Date.now(), can: { putBack: true } }));
  await press('Publish all of it now');
  if (button('Publish now')) await press('Publish now');
  expect(asked.at(-1)!).toEqual(['POST /api/editor/releases/r/publish', { seen: [{ id: 'eone', seen: 'sone' }, { id: 'etwo', seen: 'stwo' }] }]);
  expect(host.textContent).toContain('All of it is online.');
  expect(button('Put back what was there before')).toBeTruthy();
  expect(button('Add drafts')).toBeUndefined();
});

it('says beside each one what is in the way, and publishes nothing', async () => {
  await show(release());
  answer = (url) => url.endsWith('/publish') ? Response.json({ error: 'release', message: '“two” is in the way.', problems: [{ id: 'two', title: 'two', message: 'It is gone.' }] }, { status: 422 }) : Response.json(release());
  await press('Publish all of it now');
  if (button('Publish now')) await press('Publish now');
  const rows = [...host.querySelectorAll('.rows li')].map((row) => row.querySelector('.field-error')?.textContent);
  expect(rows).toEqual([undefined, 'It is gone.']);
  expect(host.textContent).not.toContain('All of it is online.');
});

it('asks for one review, of whom and by when', async () => {
  await show(release());
  await act(() => host.querySelector<HTMLInputElement>('.ask-who input[type=checkbox]')!.click());
  await type(host.querySelector<HTMLInputElement>('.ask-due input')!, '2031-05-01');
  answer = () => Response.json(release({ review: 'in_review', submittedBy: 'Ana', asked: [{ id: 'u', name: 'Cem' }], dueOn: '2031-05-01', conflict: 'submitted' }));
  await press('Send for review');
  expect(asked.at(-1)![1]).toMatchObject({ action: 'submit', reviewers: ['u'], due_on: '2031-05-01' });
  expect(host.textContent).toContain('Asked: Cem');
  expect(host.textContent).toContain('You sent it, so somebody else has to approve it.');
  expect(button('Approve')).toBeUndefined();
});

it('wants to know what should change before it sends that back', async () => {
  await show(release({ review: 'in_review', submittedBy: 'Ana', can: { approve: true, requestChanges: true } }));
  await press('Ask for changes');
  expect(asked).toEqual([]);
  expect(host.textContent).toContain('Say what should change.');
  await type(host.querySelector('textarea')!, 'The date');
  await press('Ask for changes');
  expect(asked.at(-1)![1]).toMatchObject({ action: 'request_changes', note: 'The date' });
});
