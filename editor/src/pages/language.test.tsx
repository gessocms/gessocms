// @vitest-environment jsdom
/** Somebody works in Spanish, which the examples speak too. */
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Dashboard } from './Dashboard';
import { Reminders } from './Reminders';

vi.mock('../words/speak', async (whole) => ({ ...(await whole<object>()), LANGUAGE: 'es' }));
vi.mock('../auth/BrushPanel', () => ({ BrushPanel: () => null, brushCode: () => '' }));

Element.prototype.scrollIntoView ??= () => {};

const host = document.createElement('div');
let sent: Record<string, unknown> | undefined;
let answers: Record<string, unknown>;
beforeEach(() => {
  globalThis.__gesso!.permissions = ['edit', 'publish', 'manageSettings', 'manageSchema'];
  document.body.append(host);
  sent = undefined;
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (init?.method !== 'POST') return Response.json(answers[url] ?? {});
    sent = JSON.parse(init.body as string);
    return Response.json({ message: 'Not now.' }, { status: 500 });
  });
});
afterEach(() => {
  render(null, host);
  localStorage.clear();
  vi.unstubAllGlobals();
});

it('asks for the language of a new site, shows the examples in it, and says when they are in English', async () => {
  answers = { '/api/editor/sites': { sites: [] } };
  await act(() => render(<Dashboard />, host));
  await vi.waitFor(() => expect(host.querySelector('.first-site')).not.toBeNull());
  const select = host.querySelector<HTMLSelectElement>('.first-site select')!;
  expect(select.value).toBe('es');
  const shown = () => host.querySelector('.sample iframe')!.getAttribute('src');
  const note = 'The examples below are in English for now.';
  expect(host.textContent).not.toContain(note);
  expect(shown()).toContain('&lang=es');
  const speak = (tag: string) => act(() => { select.value = tag; select.dispatchEvent(new Event('change', { bubbles: true })); });
  await speak('de');
  expect(host.textContent).toContain(note);
  expect(shown()).toContain('&lang=de');
  await speak('es');
  const name = host.querySelector<HTMLInputElement>('.first-site input')!;
  await act(() => { name.value = 'Flores Lucía'; name.dispatchEvent(new Event('input', { bubbles: true })); });
  await act(() => host.querySelector<HTMLInputElement>('.starter.blank input')!.click());
  await act(async () => { host.querySelector('form')!.requestSubmit(); });
  await vi.waitFor(() => expect(sent).toBeDefined());
  expect(sent).toMatchObject({ title: 'Flores Lucía', starter: 'blank', lang: 'es' });
});

it('says itself that a site needs a name, instead of the browser', async () => {
  answers = { '/api/editor/sites': { sites: [] } };
  await act(() => render(<Dashboard />, host));
  await vi.waitFor(() => expect(host.querySelector('.first-site')).not.toBeNull());
  expect(host.querySelector('form')!.noValidate).toBe(true);
  await act(async () => { host.querySelector('form')!.requestSubmit(); });
  const name = host.querySelector<HTMLInputElement>('.first-site input')!;
  expect(name.getAttribute('aria-invalid')).toBe('true');
  expect(document.getElementById(name.getAttribute('aria-describedby')!)!.textContent).toBe('Site name is required.');
  expect(document.activeElement).toBe(name);
  expect(sent).toBeUndefined();
});

it('says that a site is still marked as English, until somebody has chosen', async () => {
  const none = { links: [], menu: [], ours: [], around: [], lists: [] };
  answers = { '/api/editor/sites/s/reminders': { ...none, noLanguage: true } };
  await act(() => render(<Reminders siteId="s" />, host));
  await vi.waitFor(() => expect(host.textContent).toContain('Your site tells browsers and Google that it is in English.'));
  expect(host.querySelector('.home-ask a')!.getAttribute('href')).toBe('?tab=Site%20settings');
  render(null, host);
  answers = { '/api/editor/sites/s/reminders': { ...none, noLanguage: false } };
  await act(async () => { render(<Reminders siteId="s" />, host); await new Promise((done) => setTimeout(done)); });
  expect(host.textContent).toBe('');
});
