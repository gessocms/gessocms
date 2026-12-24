// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Threads } from './Threads';

const host = document.body.appendChild(document.createElement('div'));
const close = vi.fn();
vi.mock('../state/role', async (real) => ({ ...(await real<object>()), can: () => true }));

beforeEach(async () => {
  Element.prototype.scrollTo ??= () => {};
  vi.stubGlobal('requestAnimationFrame', (go: () => void) => (go(), 0));
  vi.stubGlobal('fetch', async (url: string) =>
    Response.json(url.endsWith('/people') ? { people: ['Ann', 'Anna Lee', 'Bo Andersson'].map((name) => ({ name })) } : { threads: [] }));
  const about = { url: '/threads', noun: 'page', part: 'block', labelOf: () => 'x', reveal: () => {}, save: async () => {}, hint: '' };
  await act(async () => render(<Threads about={about} onClose={close} />, host));
  await vi.waitFor(() => expect(host.querySelector('footer button')).toBeTruthy());
  await act(() => host.querySelector<HTMLElement>('footer button')!.click());
});
afterEach(() => { render(null, host); vi.unstubAllGlobals(); close.mockReset(); });

const box = () => host.querySelector('textarea')!;
const type = (text: string) => act(() => {
  box().value = text;
  box().setSelectionRange(text.length, text.length);
  box().dispatchEvent(new InputEvent('input', { bubbles: true }));
});
/** Whether the text box may still do what it does with this key. */
async function press(key: string, more: KeyboardEventInit = {}): Promise<boolean> {
  let free = true;
  await act(() => void (free = box().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...more }))));
  return free;
}
const marked = () => host.querySelector('[aria-selected=true]')?.textContent;

it('puts the highlighted person in with Enter or Tab', async () => {
  await type('Hi @an');
  expect(marked()).toBe('@Ann');
  expect(document.getElementById(box().getAttribute('aria-activedescendant')!)!.textContent).toBe('@Ann');
  expect(await press('Enter')).toBe(false);
  expect(box().value).toBe('Hi @Ann ');
  expect(host.querySelector('[role=listbox]')).toBeNull();
  expect(await press('Enter'), 'a new line again').toBe(true);

  await type('Hi @an');
  await press('ArrowDown');
  await press('ArrowDown');
  expect(marked()).toBe('@Bo Andersson');
  await press('ArrowDown');
  await press('ArrowUp');
  expect(await press('Tab')).toBe(false);
  expect(box().value).toBe('Hi @Bo Andersson ');
});

it('leaves keys alone that are not for the list', async () => {
  await type('Hi @Ann ');
  expect(await press('Enter'), 'a name that is there stays').toBe(true);
  await type('Hi @bo');
  expect(await press('Tab', { shiftKey: true })).toBe(true);
  expect(await press('Enter', { isComposing: true })).toBe(true);
  await press('Escape');
  expect(close, 'Escape closes the list first').not.toHaveBeenCalled();
  expect(host.querySelector('[role=listbox]')).toBeNull();
  expect(await press('Enter')).toBe(true);
  expect(box().value).toBe('Hi @bo');
});

it.each([204, 404])('deletes only what a guest began, after asking (%i)', async (status) => {
  const message = { id: 'm', authorName: 'Max', guest: true, body: 'Cheap watches', createdAt: '2026-12-24T09:00:00Z' };
  const thread = (id: string, first: object) => ({ id, nodeId: null, status: 'open', messages: [{ ...message, ...first }] });
  const calls: string[] = [];
  vi.stubGlobal('fetch', async (url: string, { method }: RequestInit = {}) => {
    if (method === 'DELETE') {
      calls.push(url);
      return status === 204 ? new Response(null, { status }) : Response.json({ message: 'gone' }, { status });
    }
    return Response.json(url.endsWith('/people') ? { people: [] }
      : { threads: [thread('t1', {}), thread('t2', { authorName: 'Ann', guest: false, body: 'Ours' })] });
  });
  render(null, host);
  const about = { url: '/threads', noun: 'page', part: 'block', labelOf: () => 'x', reveal: () => {}, save: async () => {}, hint: '' };
  await act(async () => render(<Threads about={about} onClose={close} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('.comment-preview')).toHaveLength(2));
  const press = (label: string) => act(async () => [...host.querySelectorAll('button')].filter((b) => b.textContent!.includes(label)).at(-1)!.click());

  await press('Ours');
  expect([...host.querySelectorAll('button')].some((b) => b.textContent === 'Delete')).toBe(false);
  await press('All comments');
  await press('Cheap watches');
  expect(host.querySelector('.comment-author bdi')?.textContent, 'a name on its own').toBe('Max');
  await press('Delete');
  expect(calls).toEqual([]);
  await press('Delete');
  await vi.waitFor(() => expect(host.querySelectorAll('.comment-preview')).toHaveLength(1));
  expect(calls).toEqual(['/threads/t1']);
  expect(host.querySelector('[role=alert]')).toBeNull();
});
