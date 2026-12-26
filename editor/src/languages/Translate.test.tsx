// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Translate } from './Translate';
import type { Pair, Said } from './api';

const host = document.createElement('div');
const text = (key: string, text: string, more: Partial<Said> = {}): Said => ({ key, kind: 'text', rich: false, text, name: null, lines: true, seen: `print of ${text}`, now: null, state: 'missing', ...more });
let pair: Pair;
let sent: [string, unknown][];

beforeEach(() => {
  sent = [];
  globalThis.__gesso!.permissions = ['edit'];
  document.body.append(host);
  pair = {
    lang: 'pt', name: 'Português', rtl: false, before: '/pt/', own: null, shared: [],
    original: { kind: 'page', id: 'p', title: 'About', path: '/about/', slug: 'about', name: 'English', rtl: false },
    texts: [text('$title', 'About', { kind: 'setting', lines: false }), text('a.text', 'Who we are'), text('b.text', '<b>Bold</b><img src=x onerror=alert(1)>', { rich: true })],
  };
  vi.stubGlobal('fetch', async (path: string, init?: RequestInit) => {
    if (init?.method && init.method !== 'GET') sent.push([`${init.method} ${path}`, JSON.parse(init.body as string)]);
    return Response.json(pair);
  });
});
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
});

async function show() {
  await act(async () => render(<Translate kind="page" id="p" lang="pt" siteId="s" back="?tab=Languages" />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('.lang-texts > li')).toHaveLength(pair.texts.length));
}
const type = (label: string, value: string) => act(() => {
  const field = host.querySelector<HTMLTextAreaElement>(`[aria-label="${label}"]`)!;
  field.value = value;
  field.dispatchEvent(new InputEvent('input', { bubbles: true }));
});
const press = (name: string) => act(async () => [...host.querySelectorAll('button')].find((button) => button.textContent === name)!.click());

it('makes the translation with what was typed and what was seen', async () => {
  await show();
  await type('Title in Português', 'Sobre\nnós');
  await type('Text in Português', 'Quem somos');
  pair = { ...pair, own: { id: 'q', title: 'Sobre nós', path: '/pt/sobre-nos/', live: false, slug: 'sobre-nos', revision: 1, layout: false }, texts: [{ ...pair.texts[0]!, now: 'Sobre nós', state: 'done' }, { ...pair.texts[1]!, now: 'Quem somos', state: 'done' }, pair.texts[2]!] };
  await press('Save as a draft');
  // A title has one line.
  expect(sent).toEqual([['POST /api/editor/pages/p/languages/pt', { texts: { $title: { text: 'Sobre nós', seen: 'print of About' }, 'a.text': { text: 'Quem somos', seen: 'print of Who we are' } } }]]);
  await vi.waitFor(() => expect(host.textContent).toContain('1 of 3 texts to translate'));
  expect(host.querySelector('a[href="?page=q"]')!.textContent).toBe('Open the translation');
});

it('says what is old, and keeps a text that still fits', async () => {
  pair.own = { id: 'q', title: 'Sobre', path: null, live: true, slug: 'sobre', revision: 7, layout: false };
  pair.texts = [text('a.text', 'Who we are now', { now: 'Quem somos', state: 'outdated' })];
  await show();
  expect(host.textContent).toContain('1 text changed');
  await press('Still right');
  await press('Save');
  expect(sent).toEqual([['PUT /api/editor/pages/p/languages/pt', { revision: 7, texts: { 'a.text': { text: 'Quem somos', seen: 'print of Who we are now' } } }]]);
});

it('draws the original without anything that runs', async () => {
  await show();
  const rich = host.querySelector('.lang-rich')!;
  expect(rich.querySelector('b, strong')!.textContent).toBe('Bold');
  expect(rich.innerHTML).not.toContain('onerror');
});

it('is there to read for whoever may not edit', async () => {
  globalThis.__gesso!.permissions = [];
  await show();
  expect([...host.querySelectorAll('textarea')].every((field) => field.disabled)).toBe(true);
  expect([...host.querySelectorAll('button')].some((button) => /Save/.test(button.textContent!))).toBe(false);
});

it('says what the words of an empty list are', async () => {
  pair.texts = [text('l.empty', 'The first post is on its way.', { kind: 'empty' })];
  await show();
  expect(host.querySelector('.lang-original small')!.textContent).toBe('Shown while the list is empty');
});

it('keeps the focus on the button that saves', async () => {
  await show();
  await type('Title in Português', 'Sobre');
  const button = [...host.querySelectorAll('button')].find((one) => one.textContent === 'Save as a draft')!;
  button.focus();
  pair = { ...pair, own: { id: 'q', title: 'Sobre', path: '/pt/sobre/', live: false, slug: 'sobre', revision: 1, layout: false } };
  await act(async () => button.click());
  await vi.waitFor(() => expect(button.textContent).toBe('Save'));
  expect(button.disabled).toBe(false);
  expect(document.activeElement).toBe(button);
});
