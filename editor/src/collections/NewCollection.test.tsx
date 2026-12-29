// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { NewCollection } from './NewCollection';

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const kit = { id: 'posts', name: 'Posts', singular_name: 'Post', description: '', route: 'blog', title_field: 'title', fields: [{ key: 'title', name: 'Title', type: 'text' }] };

it('makes the pages with a kit, and asks before a changed name is lost', async () => {
  const sent: unknown[] = [];
  vi.stubGlobal('fetch', async (_url: string, init?: RequestInit) => {
    if (init?.method === 'POST') sent.push(JSON.parse(String(init.body)));
    return Response.json(sent.length ? { id: 'c', name: 'Posts' } : { kits: [kit] });
  });
  const ask = vi.fn(() => false);
  vi.stubGlobal('confirm', ask);
  const close = vi.fn();
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<NewCollection siteId="s" kit="posts" known={[]} close={close} />, host));
  await vi.waitFor(() => expect([...host.querySelectorAll('input')][1]?.value).toBe(kit.singular_name));
  expect(host.textContent).toContain('/blog/');
  const [, one] = host.querySelectorAll('input');
  const button = (name: string) => [...host.querySelectorAll('button')].find((b) => (b.ariaLabel ?? b.getAttribute('aria-label') ?? b.textContent) === name)!;
  act(() => { one.value = 'Story'; one.dispatchEvent(new Event('input', { bubbles: true })); });
  act(() => button('Close dialog').click());
  expect(ask).toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
  await act(async () => { button('Create').click(); await new Promise((done) => setTimeout(done)); });
  expect(sent).toEqual([{ name: 'Posts', singular_name: 'Story', kit: 'posts', related: false, pages: true, language: 'en' }]);
  render(null, host);
  vi.unstubAllGlobals();
});
