// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Installed } from './addonFilesApi';
import { AddonFiles } from './AddonFiles';
import { AlsoInstalled } from './Extensions';

vi.mock('../state/role', async (original) => ({ ...(await original<object>()), can: () => true }));

const hours: Installed = {
  id: 'opening-hours', name: 'Opening hours', version: '1.0.0', author: 'Ada', license: 'MIT', about: 'Days', website: 'javascript:go()', canUpdate: true,
  blocks: [{ id: 'week', name: 'Week', about: '' }], sha256: 'a'.repeat(64), installedAt: 0, earlier: [],
  program: { uses: ['pages.change', 'schedule'], settings: [], formats: [], every: 'day' },
  state: { isOn: false, allowed: [], settings: {} },
};
let box: HTMLElement;
let calls: { path: string; method: string; body: unknown }[];
let answers: Record<string, unknown>;

beforeEach(() => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
  box = document.body.appendChild(document.createElement('div'));
  calls = [];
  answers = { 'GET /addons': { addons: [structuredClone(hours)], canChange: true, canLoad: true, canRun: true } };
  vi.stubGlobal('fetch', vi.fn(async (path: string, init: RequestInit = {}) => {
    const method = init.method ?? 'GET';
    const short = path.replace('/api/editor/sites/s', '');
    calls.push({ path: short, method, body: typeof init.body === 'string' ? JSON.parse(init.body) : init.body });
    const answer = answers[`${method} ${short}`];
    return answer === undefined ? new Response('{"message":"No"}', { status: 404 }) : new Response(JSON.stringify(answer));
  }));
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

const button = (name: string) => [...box.querySelectorAll('button')].find((b) => b.textContent === name)!;
async function open(writer = true): Promise<void> {
  await act(() => render(<AddonFiles siteId="s" writer={writer} />, box));
  await vi.waitFor(() => expect(box.querySelector('article, .g-empty')).not.toBeNull());
}

it('asks nobody but this server, and nothing outside before a click', async () => {
  await open();
  expect(calls.map(({ method, path }) => `${method} ${path}`)).toEqual(['GET /addons']);
  // An address that is none of the web is no link.
  expect(box.querySelector('a[href^="javascript"]')).toBeNull();
  answers['POST /addons/opening-hours/newest'] = { version: '1.0.0', address: 'https://example.test/a.json', sha256: 'b'.repeat(64), isNewer: false };
  await act(() => button('Look for an update').click());
  await vi.waitFor(() => expect(box.textContent).toContain('Version 1.0.0 is the newest.'));
});

it('allows a program only what is ticked', async () => {
  await open();
  expect(box.textContent).toContain('It does nothing until you tick something here.');
  expect(button('Save').disabled).toBe(true);
  answers['PUT /addons/opening-hours/program'] = { ...hours, state: { isOn: true, allowed: ['schedule'], settings: {} } };
  await act(() => box.querySelectorAll<HTMLInputElement>('.addon-check input')[1].click());
  await act(() => button('Save').click());
  await vi.waitFor(() => expect(box.textContent).toContain('It does only what is ticked here.'));
  expect(calls.at(-1)!.body).toEqual({ isOn: true, allowed: ['schedule'], settings: {} });
  await act(() => button('Stop it').click());
  expect(calls.at(-1)!.body).toEqual({ isOn: false, allowed: [], settings: {} });
});

it('shows what is in a file before it installs it', async () => {
  answers['GET /addons'] = { addons: [], canChange: true, canLoad: true, canRun: true };
  await open();
  await act(() => button('Add from a file').click());
  const { sha256: _, installedAt: __, earlier: ___, state: ____, ...about } = hours;
  answers['POST /addon-file'] = { ...about, file: 'c'.repeat(64), size: 10, replaces: null };
  const input = box.querySelector<HTMLInputElement>('input[type=file]')!;
  Object.defineProperty(input, 'files', { value: [new File(['{}'], 'a.json')] });
  await act(() => void input.dispatchEvent(new Event('change', { bubbles: true })));
  await vi.waitFor(() => expect(box.textContent).toContain('Change pages for visitors'));
  expect(box.querySelector('iframe')!.getAttribute('sandbox')).toBe('');
  expect(calls.some(({ path, method }) => path === '/addons' && method === 'POST')).toBe(false);
  answers['POST /addons'] = hours;
  await act(() => button('Install').click());
  await vi.waitFor(() => expect(box.querySelector('article')).not.toBeNull());
  expect(calls.at(-1)!.body).toEqual({ file: 'c'.repeat(64) });
  expect(box.textContent).toContain('“Opening hours” is installed.');
});

it('has no way to change anything for whoever may only look', async () => {
  answers['GET /addons'] = { addons: [hours], canChange: false, canLoad: true, canRun: true };
  await open();
  expect(button('Remove')).toBeUndefined();
  expect(button('Add from a file')).toBeUndefined();
  expect(box.querySelector<HTMLFieldSetElement>('.addon-program fieldset')!.disabled).toBe(true);
});

it('is named under what is installed as well', async () => {
  const open = vi.fn();
  await act(() => render(<AlsoInstalled siteId="s" alone open={open} />, box));
  await vi.waitFor(() => expect(box.textContent).toContain('Opening hours'));
  expect(box.textContent).not.toContain('Nothing installed yet.');
  await act(() => box.querySelector('button')!.click());
  expect(open).toHaveBeenCalled();
  render(null, box);
  answers['GET /addons'] = { addons: [], canChange: true, canLoad: true, canRun: true };
  await act(() => render(<AlsoInstalled siteId="s" alone open={open} />, box));
  await vi.waitFor(() => expect(box.textContent).toBe('Nothing installed yet.'));
});
