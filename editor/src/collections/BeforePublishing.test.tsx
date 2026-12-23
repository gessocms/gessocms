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
const ada = { id: 'ada', title: 'Ada', kind: 'item' } as const;
const design = { id: 'd', title: 'The design of “Posts”', kind: 'template' } as const;

let host = document.createElement('div');
const publish = vi.fn(), reveal = vi.fn(), close = vi.fn();
function show(found: Checks) {
  document.body.append(host);
  act(() => render(<BeforePublishing id="i" one="post" checks={found} live={false} busy={false} publish={publish} reveal={reveal} close={close} />, host));
}
const button = (text: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === text)!;
afterEach(() => { render(null, host); host.remove(); vi.clearAllMocks(); });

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
