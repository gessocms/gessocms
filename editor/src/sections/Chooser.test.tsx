// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import type { Node } from '../state';
import { createStore } from '../state/edits';
import { Chooser } from './Chooser';

const s = createStore();
let box: HTMLElement;
let inSight: (() => void)[];
const own = { texts: { contact: { form: 'F' } }, missing: ['latest'] };

beforeEach(async () => {
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
    this.dispatchEvent(new Event('close'));
  };
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  vi.stubGlobal('matchMedia', () => ({ matches: false }));
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private readonly seen: (entries: { isIntersecting: boolean }[]) => void) {}
    observe(box: Element) { inSight.push(() => box.isConnected && this.seen([{ isIntersecting: true }])); }
    disconnect() {}
  });
  inSight = [];
  vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true, status: 200, json: async () => own }));
  box = document.body.appendChild(document.createElement('div'));
  s.load(structuredClone(fixturePage));
  globalThis.__gesso = { store: s, permissions: ['design'] } as unknown as typeof globalThis.__gesso;
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

const root = () => s.getState().page!.root;
const card = (name: string) => [...box.querySelectorAll<HTMLButtonElement>('li button')].find((b) => b.textContent === name);
async function open(close = vi.fn(), added = vi.fn()) {
  await act(() => render(<Chooser root={root()} selection={null} site="site" onAdded={added} close={close} />, box));
  await vi.waitFor(() => expect(card('Latest posts')!.disabled).toBe(true));
  return { close, added };
}

it('shows every section as it would look on this site', async () => {
  await open();
  // Only those in sight are asked for, and nobody gets into them with the keyboard.
  expect(box.querySelector('iframe')).toBeNull();
  await act(() => inSight.slice(0, 6).forEach((come) => come()));
  expect(box.querySelectorAll('iframe')).toHaveLength(6);
  await act(() => inSight.slice(6).forEach((come) => come()));
  const shown = [...box.querySelectorAll('iframe')];
  expect(shown).toHaveLength(48);
  expect([...box.querySelectorAll('h3')].map((n) => n.textContent)).toContain('What you offer');
  expect(shown[0].getAttribute('src')).toBe('/api/editor/sites/site/sections/opening/preview');
  expect(shown.every((frame) => frame.tabIndex === -1)).toBe(true);
  expect(document.activeElement).toBe(box.querySelector('input'));
  expect(box.textContent).toContain('You need a list of posts for this one.');
  // What fits nowhere else comes last.
  expect(box.querySelectorAll('h3')[0].textContent).toBe('Openings');
  expect([...box.querySelectorAll('h3')].at(-1)!.textContent).toBe('More');
});

it('shows them dark while the canvas is dark', async () => {
  s.set({ shown: { dark: true } });
  await open();
  await act(() => inSight[0]());
  s.set({ shown: undefined });
  expect(box.querySelector('iframe')!.getAttribute('src')).toMatch(/preview\?dark=true$/);
});

it('makes the posts that a section lists', async () => {
  const asked = vi.mocked(fetch);
  await open();
  const make = [...box.querySelectorAll('button')].filter((b) => b.textContent === 'Make a list of posts');
  expect(make).toHaveLength(1);
  asked.mockImplementation(async (_, init) => ({ ok: true, status: 200, json: async () => (init?.method === 'POST' ? { id: 'P' } : { texts: {}, missing: [] }) }) as Response);
  await act(() => make[0].click());
  await vi.waitFor(() => expect(card('Latest posts')!.disabled).toBe(false));
  const [, init] = asked.mock.calls.find(([, one]) => one?.method === 'POST')!;
  expect(JSON.parse(String(init!.body))).toMatchObject({ kit: 'posts', pages: true });
});

it('finds a section by other words than its name', async () => {
  await open();
  const type = (value: string) => act(() => {
    const search = box.querySelector<HTMLInputElement>('input[type=search]')!;
    search.value = value;
    search.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await type('testimonials');
  expect([...box.querySelectorAll('li strong')].map((n) => n.textContent)).toEqual(['Words from customers']);
  expect(box.querySelector('h3')).toBeNull();
  for (const [word, section] of [['newsletter', 'Contact with form'], ['booking', 'Opening with form'], ['prices', 'Compare offers'], ['prices', 'One offer in full']]) {
    await type(word);
    expect([...box.querySelectorAll('li strong')].map((n) => n.textContent), word).toContain(section);
  }
  await type('footer');
  expect(box.querySelector('[role=status]')!.textContent).toContain('under Menu and footer');
  await type('spaceship');
  expect(box.querySelector('[role=status]')!.textContent).toBe('No section fits these words.');
});

it('puts a section above the one it was asked for', async () => {
  const at = root().children[1].id;
  await act(() => render(<Chooser root={root()} selection={at} above site="site" close={() => {}} />, box));
  await act(() => card('Contact with form')!.click());
  expect(root().children[2].id).toBe(at);
});

it('adds the section with what the site has for it, and goes to its first words', async () => {
  const { close, added } = await open();
  await act(() => card('Contact with form')!.click());
  await vi.waitFor(() => expect(added).toHaveBeenCalled());
  const section = root().children.at(-1)!;
  const all = (node: Node): Node[] => [node, ...node.children.flatMap(all)];
  expect(all(section).find((n) => n.kind === 'form')!.props).toEqual({ form: 'F' });
  const title = all(section).find((n) => n.kind === 'heading')!;
  expect(added).toHaveBeenCalledWith(title.id);
  expect(s.getState().selection).toBe(title.id);
  expect(close).toHaveBeenCalled();
});

it('leaves the whole section selected for whoever builds with it', async () => {
  await act(() => render(<Chooser root={root()} selection={null} site="site" close={() => {}} />, box));
  await act(() => card('Prices')!.click());
  await vi.waitFor(() => expect(box.querySelector('dialog')!.open).toBe(false));
  expect(s.getState().selection).toBe(root().children.at(-1)!.id);
});
