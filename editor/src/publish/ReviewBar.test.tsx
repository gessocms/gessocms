// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { NEW } from '../state/standing';
import { approvedGoes, type Checks } from './checks';
import { ReviewBar } from './ReviewBar';
import type { Subject } from './subject';

const waiting = { status: 'in_review', revision: 'r1', note: 'Is the date right?', submitted_by: 'Wim', reviewed_by: null, required: true, can_submit: false, can_approve: true, can_request_changes: true, can_bypass: false, can_withdraw: false, conflict: null, history: [], outside: [] as object[] };
let answer: object;
let sent: unknown[] = [];
let refuse = 0;
const host = document.createElement('div');
const subject: Subject = { kind: 'item', id: 'i', one: 'post', name: 'Soup', flush: vi.fn(async () => {}), refresh: vi.fn(async () => {}), publish: vi.fn() };
const otherwise = vi.fn(), close = vi.fn(), publish = vi.fn(async () => {}), compare = vi.fn();
const settle = () => act(async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); await new Promise((done) => setTimeout(done)); });
const button = (name: string) => [...host.querySelectorAll('button')].find((el) => (el.textContent || el.getAttribute('aria-label')) === name);
const press = async (name: string) => {
  await act(() => button(name)!.click());
  await settle();
};
const show = async (more: object = {}, stamp = '1') => {
  await act(() => render(<ReviewBar subject={subject} stamp={stamp} gist={async () => '“4” is now “48”'} otherwise={otherwise} compare={compare} close={close} {...more} />, host));
  await settle();
};

beforeEach(() => {
  document.body.append(host);
  Element.prototype.scrollIntoView ??= () => {};
  globalThis.__gesso!.permissions = ['edit', 'approve'];
  answer = waiting;
  sent = [];
  refuse = 0;
  vi.stubGlobal('fetch', async (_: string, init?: RequestInit) => {
    if (init?.method !== 'POST') return Response.json(answer);
    sent.push(JSON.parse(init.body as string));
    if (refuse) return Response.json({ error: 'conflict', message: 'Draft changed.' }, { status: refuse });
    return Response.json({ ...waiting, status: 'approved', can_approve: false, can_request_changes: false, outside: undefined });
  });
});
afterEach(() => {
  render(null, host);
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it('says who asks, what changes and where it leads, before the buttons', async () => {
  answer = { ...waiting, outside: [{ what: 'link', url: 'https://shop.test/?a=1' }] };
  await show();
  const text = host.textContent!;
  const order = ['Wim asks you to look at this.', 'Is the date right?', '“4” is now “48”', 'Leads to 1 new address outside your site', 'https://shop.test/?a=1', 'Then somebody else has to approve it.', 'Approve'].map((part) => text.indexOf(part));
  expect(order.every((at, i) => at >= 0 && at > (order[i - 1] ?? -1))).toBe(true);
  expect(host.querySelector('a[href*="shop.test"], dialog')).toBeNull();
  expect(button('Approve and publish')).toBeUndefined();
  await press('See what changed');
  expect(compare).toHaveBeenCalled();
});

it('takes the keyboard to the bar, and leaves it with somebody who writes', async () => {
  await show();
  expect(document.activeElement).toBe(host.querySelector('.review-bar'));
  render(null, host);
  const field = document.createElement('textarea');
  document.body.append(field);
  field.focus();
  await show();
  expect(document.activeElement).toBe(field);
  field.remove();
});

it('approves what is on screen, and publishes it in the same step', async () => {
  await show({ publish });
  expect(host.textContent).toContain('No new links to other sites');
  await press('Approve and publish');
  expect(sent).toEqual([{ action: 'approve', revision: 'r1', note: '' }]);
  expect(publish).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledOnce();
});

it('wants a note before it asks for changes, and says what became of it', async () => {
  await show();
  await press('Ask for changes');
  expect(sent).toEqual([]);
  expect(host.querySelector('[role=alert]')!.textContent).toBe('Write what should change.');
  const note = host.querySelector('textarea')!;
  expect(document.activeElement).toBe(note);
  await act(() => { note.value = 'Not yet.'; note.dispatchEvent(new Event('input', { bubbles: true })); });
  await press('Ask for changes');
  expect(sent).toEqual([{ action: 'request_changes', revision: 'r1', note: 'Not yet.' }]);
  expect(document.activeElement!.textContent).toBe('You asked for changes. Wim finds your note here and on Home.');
});

it('reads the review again when somebody wrote in the meantime, and publishes nothing', async () => {
  await show({ publish });
  refuse = 409;
  answer = { ...waiting, revision: 'r2' };
  await press('Approve and publish');
  expect(publish).not.toHaveBeenCalled();
  expect(host.textContent).toContain('Draft changed.');
  refuse = 0;
  await settle();
  await press('Approve');
  expect(sent.at(-1)).toMatchObject({ revision: 'r2' });
});

it('begins the next round by itself when the text is sent again', async () => {
  const round = (round: number) => act(() => void dispatchEvent(new CustomEvent('gesso:draft', { detail: { id: 'i', round } })));
  await show();
  await round(1);
  const note = host.querySelector('textarea')!;
  await act(() => { note.value = 'Not yet.'; note.dispatchEvent(new Event('input', { bubbles: true })); });
  await press('Ask for changes');
  // Their own answer moved the review on as well.
  answer = { ...waiting, status: 'changes_requested', can_approve: false, can_request_changes: false };
  await round(2);
  await settle();
  expect(host.textContent).toContain('You asked for changes.');
  answer = { ...waiting, revision: 'r3', note: 'Now with the day.' };
  await round(3);
  await settle();
  expect(host.textContent).not.toContain('You asked for changes.');
  expect(host.textContent).toContain('Now with the day.');
  expect(document.activeElement).toBe(host.querySelector('.review-bar'));
  await press('Approve');
  expect(sent.at(-1)).toMatchObject({ action: 'approve', revision: 'r3' });
});

it('offers to send it on after a correction', async () => {
  await show();
  answer = { ...waiting, status: 'draft', can_approve: false, can_request_changes: false, can_submit: true, reviewers: ['Cat'], outside: undefined };
  await show({}, '2');
  expect(host.textContent).toContain('Cat can approve it');
  expect(button('Approve')).toBeUndefined();
  await press('Send for review');
  expect(sent).toEqual([{ action: 'submit', revision: 'r1', note: '', reviewers: [], due_on: null }]);
});

it('leaves to the panel what is not to be decided', async () => {
  answer = { ...waiting, can_approve: false, can_request_changes: false };
  await show();
  expect(otherwise).toHaveBeenCalledOnce();
  expect(subject.refresh).not.toHaveBeenCalled();
});

it('publishes after an approval only what brings no question', () => {
  const checks: Checks = { seen: 's', path: '/', url: null, live: '/', findings: [], drafts: [], standing: { ...NEW, public: true, pending: 'changes' }, waiting: [{ name: 'Wim', agent: false, edits: 1, at: 0 }], review: false, menu: null, atOnce: false };
  expect(approvedGoes(checks)).toBe(true);
  expect(approvedGoes({ ...checks, review: true })).toBe(false);
  expect(approvedGoes({ ...checks, standing: NEW })).toBe(false);
  expect(approvedGoes({ ...checks, waiting: [{ name: 'Claude', agent: true, edits: 1, at: 0 }] })).toBe(false);
  expect(approvedGoes({ ...checks, findings: [{ code: 'link', level: 'warn', title: '', message: '' }] })).toBe(false);
  expect(approvedGoes({ ...checks, findings: [{ code: 'link', level: 'warn', title: '', message: '', known: true }] })).toBe(true);
});
