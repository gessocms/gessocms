// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import './state';
import { neverOpens } from './pages/NoPage';

const openPage = vi.fn<() => Promise<unknown>>();
vi.mock('./shell/lazyPages', () => ({ loadPages: async () => ({ openPage, neverOpens }) }));
vi.mock('./shell', () => ({ Shell: ({ error }: { error: string | null }) => <p>{error ? 'Shell: ' + error : 'Shell'}</p> }));

const { App } = await import('./App');
afterEach(() => vi.unstubAllGlobals());

async function shown(answer: () => Promise<unknown>): Promise<HTMLElement> {
  history.replaceState(null, '', '/editor/?page=p1');
  openPage.mockImplementation(answer);
  const host = document.body.appendChild(document.createElement('div'));
  await act(async () => render(<App />, host));
  await vi.waitFor(() => expect(host.textContent).not.toBe('Shell'));
  return host;
}

it('tells a page that is not there from one that did not load', async () => {
  const gone = await shown(() => Promise.reject(new Error('404')));
  expect(gone.textContent).toContain('This page is not here.');
  expect(gone.querySelector('a')!.getAttribute('href')).toBe('/editor/?tab=Pages');
  expect(gone.querySelector('button')).toBeNull();
  // Back to a page that is there.
  openPage.mockResolvedValue({ id: 'p2' });
  history.replaceState(null, '', '/editor/?page=p2');
  await act(async () => void dispatchEvent(new PopStateEvent('popstate')));
  await vi.waitFor(() => expect(gone.textContent).toBe('Shell'));
  render(null, gone);

  const outside = await shown(() => Promise.reject(new Error('403')));
  expect(outside.textContent).toContain('outside the part of the site');
  render(null, outside);

  const lost = await shown(() => Promise.reject(new TypeError('Failed to fetch')));
  expect(lost.textContent).toBe('Shell: This page did not open. Nothing is lost.');
  render(null, lost);
});
