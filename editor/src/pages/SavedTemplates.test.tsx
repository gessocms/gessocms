// @vitest-environment jsdom
import { render, type VNode } from 'preact';
import { act } from 'preact/test-utils';
import { beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { SavedTemplates, saveAsTemplate } from './SavedTemplates';
import { MakeFile, UseFile } from './TemplateFiles';
import type { Contents, Looked } from './templatesApi';

HTMLElement.prototype.scrollIntoView ??= () => {};
HTMLElement.prototype.togglePopover ??= function (this: HTMLElement) {
  this.dispatchEvent(Object.assign(new Event('toggle'), { newState: 'open' }));
  return true;
};
HTMLElement.prototype.hidePopover ??= () => {};
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const holds: Contents = {
  template: { name: 'Flower shop', about: 'For a small shop', author: 'Rosa', licence: 'CC0' },
  pages: [{ name: 'Home', slug: 'home' }, { name: 'Prices', slug: 'prices' }], parts: [{ name: 'Banner' }],
  collections: [], forms: ['Ask us'], pictures: 3, entries: 0, look: true, size: 1_500_000,
  notes: [{ left: 'picture_elsewhere', what: 'other.example', count: 2 }, { left: 'logo', what: '', count: 1 }],
};
const looked: Looked = { ...holds, file: 'abc', leads_to: ['shop.example'], shows: ['maps.example'] };
const uploads: string[] = [];
vi.mock('../api/upload', () => ({ sendForm: async (path: string) => { uploads.push(path); return Response.json(looked); } }));

const sent: [string, string, unknown][] = [];
let answers: Record<string, () => Response>;
let host: HTMLElement;

beforeEach(() => {
  document.body.replaceChildren();
  host = document.body.appendChild(document.createElement('div'));
  sent.length = uploads.length = 0;
  answers = {};
  globalThis.__gesso!.permissions = ['edit', 'design', 'manageAppearance'];
  vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
    sent.push([init.method ?? 'GET', url, init.body && JSON.parse(init.body as string)]);
    const key = Object.keys(answers).find((part) => url.includes(part));
    return key ? answers[key]() : Response.json({});
  });
});

const show = (view: VNode) => act(() => render(view, host));
const button = (name: string) => {
  const found = [...document.querySelectorAll<HTMLElement>('button, a')].find((b) => b.textContent === name);
  if (!found) throw new Error(`no ${name} in ${document.body.textContent}`);
  return found;
};
const click = (name: string) => act(async () => button(name).click());
const type = (input: HTMLInputElement, text: string) => act(() => {
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});

it('saves a page under a name, and says when the name is taken', async () => {
  answers['page-templates'] = () => Response.json({ error: 'validation', field: 'name', message: 'There is one already.' }, { status: 422 });
  const done = saveAsTemplate({ id: 'p', name: 'Offer', slug: 'offer', siteId: 's' });
  await act(async () => {});
  const name = document.querySelector<HTMLInputElement>('dialog input')!;
  expect(name.value).toBe('Offer');
  // The dialog opens with the cursor in it.
  expect(name.autofocus).toBe(true);
  const save = () => act(async () => { document.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  await save();
  await vi.waitFor(() => expect(document.body.textContent).toContain('There is one already.'));
  expect(name.getAttribute('aria-invalid')).toBe('true');
  answers['page-templates'] = () => Response.json({ id: 't', name: 'Summer', created_at: 1 }, { status: 201 });
  await type(name, 'Summer');
  await save();
  expect(await done).toBe('Summer');
  expect(sent.at(-1)).toEqual(['POST', '/api/editor/sites/s/page-templates', { page: 'p', name: 'Summer' }]);
  expect(document.querySelector('dialog')).toBeNull();
});

it('lists what was saved and asks before one is gone', async () => {
  answers['page-templates/a'] = () => new Response(null, { status: 204 });
  answers['page-templates'] = () => Response.json({ templates: [{ id: 'a', name: 'Offer', created_at: 1 }, { id: 'b', name: 'Team', created_at: 2 }] });
  await show(<SavedTemplates siteId="s" />);
  await vi.waitFor(() => expect(host.querySelectorAll('li')).toHaveLength(2));
  await act(async () => host.querySelector<HTMLElement>('li button')!.click());
  await click('Delete');
  expect(document.body.textContent).toContain('Pages that were made from it stay');
  expect(sent.some(([method]) => method === 'DELETE')).toBe(false);
  await act(async () => document.querySelector<HTMLElement>('dialog .g-button--danger')!.click());
  await vi.waitFor(() => expect(host.querySelectorAll('li')).toHaveLength(1));
  expect(host.textContent).toContain('Team');
});

it('shows what is in a file before anything of it is added', async () => {
  answers['template-file/abc'] = () => Response.json({ pages: [{ id: '1' }, { id: '2' }], parts: [], collections: [], forms: 1, pictures: 3 }, { status: 201 });
  await show(<UseFile siteId="s" close={() => {}} />);
  const input = document.querySelector<HTMLInputElement>('input[type=file]')!;
  Object.defineProperty(input, 'files', { value: [new File(['x'], 'shop.gesso.zip')] });
  await act(async () => { input.dispatchEvent(new Event('change', { bubbles: true })); });
  await vi.waitFor(() => expect(document.body.textContent).toContain('Flower shop'));
  const text = document.body.textContent!;
  for (const part of ['by Rosa', 'Licence: CC0', 'Home, Prices', 'Ask us', 'shop.example', 'Pictures from other websites: other.example', 'Your logo']) expect(text).toContain(part);
  expect(text).toContain('It shows content from maps.example.');
  // The frame runs nothing, whatever the file holds. It may only ask for the pictures of the file as this person.
  const frame = () => document.querySelector('iframe')!;
  expect(frame().getAttribute('sandbox')).toBe('allow-same-origin');
  expect(frame().getAttribute('src')).toBe('/api/editor/sites/s/template-file/abc/pages/0?look=false');
  expect(sent.filter(([method]) => method === 'POST')).toEqual([]);
  await act(() => document.querySelector<HTMLElement>('input[type=checkbox]')!.click());
  expect(frame().getAttribute('src')).toContain('look=true');
  await click('Add to the site');
  await vi.waitFor(() => expect(document.body.textContent).toContain('2 pages are with your drafts now'));
  expect(document.body.textContent).toContain('Its colors and fonts are online already.');
  expect(sent.at(-1)).toEqual(['POST', '/api/editor/sites/s/template-file/abc', { look: true }]);
});

it('offers the look only to people who may change it', async () => {
  globalThis.__gesso!.permissions = ['edit', 'design'];
  await show(<UseFile siteId="s" close={() => {}} />);
  const input = document.querySelector<HTMLInputElement>('input[type=file]')!;
  Object.defineProperty(input, 'files', { value: [new File(['x'], 'shop.gesso.zip')] });
  await act(async () => { input.dispatchEvent(new Event('change', { bubbles: true })); });
  await vi.waitFor(() => expect(document.body.textContent).toContain('Flower shop'));
  expect(document.querySelector('input[type=checkbox]')).toBeNull();
});

it('says what goes into a file before it is downloaded', async () => {
  answers['/pages?'] = () => Response.json({ pages: [{ id: 'p1', title: 'Home', slug: '' }, { id: 'p2', title: 'Prices', slug: 'prices' }] });
  answers['template-file/contents'] = () => Response.json(holds);
  await show(<MakeFile siteId="s" close={() => {}} />);
  const go = button('Continue') as HTMLButtonElement;
  expect(go.disabled).toBe(true);
  await type(document.querySelector<HTMLInputElement>('form input')!, 'Prices & more');
  await act(() => document.querySelectorAll<HTMLElement>('input[type=radio]')[1].click());
  expect(go.disabled).toBe(true);
  await vi.waitFor(() => expect(document.querySelectorAll('.template-pages input')).toHaveLength(2));
  await act(() => document.querySelectorAll<HTMLElement>('.template-pages input')[1].click());
  await act(async () => { document.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  await vi.waitFor(() => expect(document.body.textContent).toContain('about 1.4 MB'));
  const query = '?name=Prices+%26+more&pages=p2&look=true&entries=false';
  expect(sent.at(-1)![1]).toBe('/api/editor/sites/s/template-file/contents' + query);
  expect(button('Download').getAttribute('href')).toBe('/api/editor/sites/s/template-file' + query);
});

it('offers every page of a large site for a file', async () => {
  const rows = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => ({ id: `p${from + i}`, title: `Page ${from + i}`, slug: `page-${from + i}` }));
  answers['after=page-199'] = () => Response.json({ pages: rows(200, 203), next_after: null });
  answers['/pages?'] = () => Response.json({ pages: rows(0, 200), next_after: 'page-199' });
  await show(<MakeFile siteId="s" close={() => {}} />);
  // Nobody waits for a list that is not wanted.
  expect(sent).toHaveLength(0);
  await act(() => document.querySelectorAll<HTMLElement>('input[type=radio]')[1].click());
  await vi.waitFor(() => expect(document.querySelectorAll('.template-pages input[type=checkbox]')).toHaveLength(203));
  await type(document.querySelector<HTMLInputElement>('.template-pages input[type=search]')!, 'page 202');
  expect(document.querySelectorAll('.template-pages input[type=checkbox]')).toHaveLength(1);
});
