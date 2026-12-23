// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { BeforePublishing } from './BeforePublishing';
import { needsALook, type Checks, type Finding } from './checks';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const finding = (code: string, level: Finding['level'], fields?: string[]): Finding => ({ code, level, title: code, message: 'About ' + code + '.', fields });
const checks = (findings: Finding[], drafts: Checks['drafts'] = []): Checks => ({ path: '/blog/soup/', findings, drafts });
const ada = { id: 'ada', title: 'Ada', kind: 'item', collection: 'Authors', suggested: true } as const;
const design = { id: 'd', title: 'Post page', kind: 'template', suggested: true } as const;
const home = { id: 'h', title: 'North Studio', kind: 'page', path: '/', suggested: true } as const;
const pulled = { id: 'p', title: 'Old news', kind: 'page', path: '/news/', suggested: false } as const;

let host = document.createElement('div');
const publish = vi.fn(), reveal = vi.fn(), close = vi.fn();
function show(found: Checks) {
  document.body.append(host);
  act(() => render(<BeforePublishing id="i" one="post" checks={found} live={false} busy={false} publish={publish} reveal={reveal} close={close} />, host));
}
const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === text)!;
afterEach(() => { render(null, host); host.remove(); vi.clearAllMocks(); localStorage.clear(); });

it('asks only when there is something to say', () => {
  expect(needsALook(checks([]))).toBe(false);
  expect(needsALook(checks([finding('noindex', 'note')]))).toBe(false);
  expect(needsALook(checks([finding('alt', 'warn')]))).toBe(true);
  expect(needsALook(checks([], [ada]))).toBe(true);
});

it('publishes the drafts that stay chosen with the item', () => {
  show(checks([finding('reference_draft', 'warn', ['author'])], [ada, design]));
  expect(host.textContent).not.toContain('About reference_draft');
  act(() => host.querySelectorAll('input')[1].click());
  act(() => button('Publish all 2').click());
  expect(publish).toHaveBeenCalledWith(['ada']);
  act(() => host.querySelector('input')!.click());
  act(() => button('Publish').click());
  expect(publish).toHaveBeenLastCalledWith([]);
});

it('does not publish what the server would refuse, and leads to the field', async () => {
  show(checks([finding('required', 'stop', ['title']), finding('alt', 'warn')]));
  expect(button('Publish').disabled).toBe(true);
  act(() => button('Go there').click());
  expect(close).toHaveBeenCalled();
  await vi.waitFor(() => expect(reveal).toHaveBeenCalledWith('title'));
});

it('names what visitors would miss, and leaves what somebody took off the site to them', () => {
  const sample = { ...ada, id: 's', title: 'Learning to prune', collection: 'Journal', sample: true };
  show(checks([finding('list_drafts', 'warn')], [pulled, home, design, sample]));
  expect([...host.querySelectorAll('.named-drafts label')].map((l) => [l.textContent, l.querySelector('input')!.checked])).toEqual([
    ['North StudioFront page', true], ['Post pageDesign of these pages', true], ['Learning to pruneJournal, sample text', true], ['Old newsPage at /news/', false],
  ]);
  expect(host.textContent).not.toContain('About list_drafts');
  act(() => button('Leave all out').click());
  act(() => button('Publish').click());
  expect(publish).toHaveBeenCalledWith([]);
});

it('does not ask again about what was left out', () => {
  show(checks([], [home, ada]));
  act(() => host.querySelector('input')!.click());
  act(() => button('Publish all 2').click());
  expect(publish).toHaveBeenCalledWith(['ada']);
  expect(needsALook(checks([finding('list_drafts', 'warn')], [home]))).toBe(false);
  expect(needsALook(checks([], [home, ada]))).toBe(true);
  // What is wrong with the text itself is still worth a look.
  expect(needsALook(checks([finding('alt', 'warn')], [home]))).toBe(true);
  // A link to a page that somebody took off leads nowhere.
  expect(needsALook(checks([finding('link_draft', 'warn')], [pulled]))).toBe(true);
  expect(needsALook(checks([], [pulled]))).toBe(false);
});
