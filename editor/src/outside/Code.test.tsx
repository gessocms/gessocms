// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { bodyOf, draftOf, OutsideCode } from './Code';

let box: HTMLElement;
let sent: unknown[];
let refused: { message: string; field: string } | undefined;
const letter = { id: '01J8Z3K4M5N6P7Q8R9S0T1V2W3', name: 'Newsletter', height: 320, html: '<form></form>', hosts: ['js.letters.example'] };
let stored: Parameters<typeof draftOf>[0];

beforeEach(() => {
  sent = [];
  refused = undefined;
  stored = { on: false, revision: 4, hosts: [], embeds: [], besideEditor: false };
  globalThis.__gesso!.permissions = ['manageSettings'];
  Element.prototype.scrollIntoView = () => {};
  box = document.body.appendChild(document.createElement('div'));
  vi.stubGlobal('fetch', async (_: string, { method = 'GET', body }: RequestInit = {}) => {
    if (method === 'GET') return Response.json(stored);
    sent.push(JSON.parse(String(body)));
    return refused ? Response.json({ code: 'validation', ...refused }, { status: 400 }) : Response.json({ ...stored, ...(sent.at(-1) as object), revision: 5 });
  });
});
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const field = (label: string) => [...box.querySelectorAll('label')].find((one) => one.textContent!.startsWith(label))!.querySelector<HTMLInputElement>('input, textarea')!;
const button = (label: string) => [...box.querySelectorAll('button')].find((one) => (one.getAttribute('aria-label') ?? one.textContent) === label)!;
const press = (label: string) => act(() => button(label).click());
const type = (label: string, value: string) => act(() => {
  const input = field(label);
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
async function show() {
  act(() => render(<OutsideCode siteId="site" />, box));
  await vi.waitFor(() => expect(button('Save')).toBeTruthy());
}

it('keeps what is stored as it is, and sends either an address or code', () => {
  const page = { id: '01J8Z3K4M5N6P7Q8R9S0T1V2W4', name: 'Booking', height: 700, address: 'https://book.example/me' };
  const draft = draftOf({ on: true, revision: 1, hosts: ['a.example', 'b.example'], embeds: [letter, page], besideEditor: false });
  expect(bodyOf(draft, 1)).toEqual({ revision: 1, on: true, hosts: ['a.example', 'b.example'], embeds: [letter, page] });
  // What somebody typed for the other of the two is not sent.
  draft.embeds[0] = { ...draft.embeds[0], pasted: false, address: 'https://letters.example/form' };
  expect(bodyOf(draft, 1).embeds[0]).toEqual({ id: letter.id, name: 'Newsletter', height: 320, address: 'https://letters.example/form' });
});

it('is off until an owner adds something, and saves it', async () => {
  await show();
  expect(field('Let code from other services').checked).toBe(false);
  expect(button('Save').disabled).toBe(true);
  await press('Add one');
  expect(field('Let code from other services').checked).toBe(true);
  await type('Name', 'Newsletter');
  await act(() => field('Code to paste').click());
  await type('Code', '');
  const code = box.querySelector<HTMLTextAreaElement>('textarea')!;
  await act(() => { code.value = letter.html; code.dispatchEvent(new Event('input', { bubbles: true })); });
  await type('Hosts it may reach', 'js.letters.example, api.letters.example');
  await press('Save');
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  expect(sent[0]).toEqual({ revision: 4, on: true, hosts: [], embeds: [{ id: '', name: 'Newsletter', height: 400, html: letter.html, hosts: ['js.letters.example', 'api.letters.example'] }] });
  await vi.waitFor(() => expect(button('Save').disabled).toBe(true));
});

it('says at the field what is wrong with it', async () => {
  stored = { ...stored, on: true, embeds: [letter] };
  refused = { field: 'embeds.0.hosts', message: 'Write only the host, such as js.example.com.' };
  await show();
  await type('Hosts it may reach', 'https://js.letters.example/x');
  await press('Save');
  await vi.waitFor(() => expect(field('Hosts it may reach').getAttribute('aria-invalid')).toBe('true'));
  expect(field('Hosts it may reach').closest('label')!.textContent).toContain('Write only the host, such as js.example.com.');
});

it('says when scripts of the pages do not run beside the editor', async () => {
  stored = { ...stored, on: true, hosts: ['chat.example'], besideEditor: true };
  await show();
  expect(box.querySelector('[role=note]')!.textContent).toContain('These scripts do not run now');
});

it('says to whom the code belongs, for somebody who is no owner', async () => {
  stored = { on: true, embeds: [{ id: letter.id, name: 'Newsletter' }] } as unknown as typeof stored;
  act(() => render(<OutsideCode siteId="site" />, box));
  await vi.waitFor(() => expect(box.textContent).toContain('Only an owner can see the code and change it.'));
  expect(box.querySelector('form')).toBeNull();
});
