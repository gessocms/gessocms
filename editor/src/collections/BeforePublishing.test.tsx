// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { BeforePublishing } from './BeforePublishing';
import { needsALook, type Checks, type Finding, type NamedDraft } from './checks';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const finding = (code: string, level: Finding['level'], fields?: string[]): Finding => ({ code, level, title: code, message: 'About ' + code + '.', fields });
const checks = (findings: Finding[], drafts: Checks['drafts'] = []): Checks => ({ path: '/blog/soup/', findings, drafts });
const ada: NamedDraft = { id: 'ada', title: 'Ada', kind: 'item', collection: 'Authors', suggested: true, ready: true, findings: [] };
const design: NamedDraft = { id: 'd', title: 'Post page', kind: 'template', suggested: true, ready: true, findings: [] };
const home: NamedDraft = { id: 'h', title: 'North Studio', kind: 'page', path: '/', suggested: true, ready: true, findings: [] };
const pulled: NamedDraft = { id: 'p', title: 'Old news', kind: 'page', path: '/news/', suggested: false, ready: true, findings: [] };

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

it('says under each ticked draft what its own check says', () => {
  const sees = (found: Finding[], draft: NamedDraft) => ({ ...draft, findings: found });
  show(checks([], [
    sees([{ ...finding('reference_draft', 'warn'), drafts: ['p'] }, finding('image_alt', 'warn'), finding('description', 'note'), finding('noindex', 'note')], ada),
    { ...pulled, findings: [finding('link_missing', 'warn')] },
  ]));
  const under = () => [...host.querySelectorAll('.named-drafts > div > div')].map((row) => [...row.querySelectorAll('li')].map((li) => li.textContent));
  expect(under()).toEqual([['About reference_draft.', 'About image_alt.', 'About description. About noindex.'], []]);
  const box = host.querySelector('input')!;
  expect(document.getElementById(box.getAttribute('aria-describedby')!)!.textContent).toContain('About image_alt.');
  // The one it points at goes out too, and brings what is open in itself.
  act(() => host.querySelectorAll('input')[1].click());
  expect(under()).toEqual([['About image_alt.', 'About description. About noindex.'], ['About link_missing.']]);
});

it('leaves a page with contact data of the starter to somebody, and says why', () => {
  const about = { ...home, ready: false, findings: [finding('sample_address', 'warn'), finding('description', 'note')] };
  expect(needsALook(checks([], [about]))).toBe(true);
  show(checks([], [about]));
  expect(host.querySelector('input')!.checked).toBe(false);
  expect(host.querySelector('.named-drafts li')!.textContent).toBe('About sample_address.');
  act(() => button('Publish').click());
  expect(publish).toHaveBeenCalledWith([]);
  // It is asked about once more when it is ready.
  expect(needsALook(checks([], [about]))).toBe(false);
  expect(needsALook(checks([], [{ ...about, ready: true, findings: [] }]))).toBe(true);
});

it('does not publish with a draft that the server would refuse', () => {
  show(checks([], [{ ...ada, ready: false, findings: [finding('required', 'stop', ['title'])] }]));
  expect(host.querySelector('.named-drafts li')!.textContent).toBe('About required.');
  expect(button('Publish').disabled).toBe(false);
  act(() => host.querySelector('input')!.click());
  expect(button('Publish all 2').disabled).toBe(true);
});

it('does not cut the list of other drafts: the dialog around it scrolls', async () => {
  // @ts-expect-error The editor does not depend on the types of Node.
  const { readFileSync } = await import('node:fs');
  const css: string = readFileSync('src/collections/alsoDrafts.css', 'utf8');
  expect(css).toContain('.named-drafts');
  expect(css).not.toMatch(/max-height|overflow:\s*(auto|scroll)/);
});
