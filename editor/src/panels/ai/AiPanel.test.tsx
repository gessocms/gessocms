// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { AiPanel } from './AiPanel';

let box: HTMLElement;
afterEach(() => { render(null, box); box.remove(); vi.unstubAllGlobals(); });

const show = async (key: object) => {
  vi.stubGlobal('__gesso', { permissions: ['edit'], useDoc: (pick: (s: object) => unknown) => pick({ page: null, selection: [] }) });
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify(key)));
  box = document.body.appendChild(document.createElement('div'));
  await act(async () => render(<AiPanel settingsOnly />, box));
  await act(async () => { await new Promise((done) => setTimeout(done)); });
};

it('says in the demo that there is no AI, and asks for no key', async () => {
  await show({ configured: false, demo: 'The demo has no AI.' });
  expect(box.textContent).toBe('The demo has no AI.');
  expect(box.querySelector('input, select, textarea, button')).toBeNull();
});

it('asks for a key everywhere else', async () => {
  await show({ configured: false });
  expect(box.querySelector('form.ai-setup')).not.toBeNull();
});

it('says in the settings what the key is for, that it costs, and what works without one', async () => {
  await show({ configured: false });
  const [line] = box.querySelectorAll('form.ai-setup p');
  expect(line!.textContent).toMatch(/Only needed for the AI tab.*charges you for each request/);
  expect(line!.querySelector('a')!.getAttribute('href')).toBe('?tab=AI%20apps');
});
