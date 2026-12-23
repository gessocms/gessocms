// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { ItemLinks } from './ItemLinks';

it('offers the items that have a page, at the address visitors use', async () => {
  const asked: string[] = [];
  vi.stubGlobal('fetch', async (url: string) => {
    asked.push(String(url));
    const body = String(url).endsWith('/sites') ? { sites: [{ id: 's' }] } : {
      items: [
        { id: 'a', title: 'Winter soup', path: '/blog/winter-soup/', state: 'draft' },
        { id: 'b', title: 'Winter', path: null, state: 'published' },
      ],
    };
    return new Response(JSON.stringify(body), { headers: { 'content-type': 'application/json' } });
  });
  const host = document.body.appendChild(document.createElement('div'));
  const pick = vi.fn();
  await act(() => render(<ItemLinks query="winter" onPick={pick} />, host));
  await vi.waitFor(() => expect(host.querySelectorAll('button')).toHaveLength(1));
  expect(asked.at(-1)).toContain('/sites/s/find?q=winter');
  host.querySelector('button')!.click();
  expect(pick).toHaveBeenCalledWith({ href: '/blog/winter-soup/', label: 'Winter soup' });
  expect(host.textContent).toContain('(draft)');
});
