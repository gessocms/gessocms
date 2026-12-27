// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import '../state';
import { AuthGate } from './AuthGate';

vi.mock('./BrushPanel', () => ({ BrushPanel: () => null }));

const host = document.createElement('div');
afterEach(() => {
  render(null, host);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it.each([true, false])('offers another language before everything that has to be read (first start: %s)', async (setupRequired) => {
  document.body.append(host);
  vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['es-ES', 'en']);
  vi.stubGlobal('fetch', async () => Response.json({ setupRequired, user: null }));
  await act(() => render(<AuthGate>app</AuthGate>, host));
  await vi.waitFor(() => expect(host.querySelector('form')).not.toBeNull());
  const offer = host.querySelector<HTMLElement>('form button, form input, form h1, form p');
  expect(offer?.textContent).toBe('Continuar en español');
  expect(offer?.lang).toBe('es');
});

it('leaves no refused answer behind for the workspace that opens after the sign-in', async () => {
  document.body.append(host);
  const ahead = ['/api/auth/status', '/api/auth/account'].map((href) =>
    Object.assign(document.createElement('link'), { rel: 'preload', href }));
  for (const link of ahead) { link.setAttribute('as', 'fetch'); document.head.append(link); }
  const asked: string[] = [];
  vi.stubGlobal('fetch', async (url: string) => {
    asked.push(new URL(url, location.href).pathname);
    return Response.json({ setupRequired: false, user: null });
  });
  await act(() => render(<AuthGate>app</AuthGate>, host));
  await vi.waitFor(() => expect(document.querySelector('link[as="fetch"]')).toBeNull());
  expect(asked).toEqual(['/api/auth/status', '/api/auth/account']);
});
