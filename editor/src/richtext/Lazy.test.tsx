// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { useState } from 'preact/hooks';
import { afterEach, expect, it, vi } from 'vitest';

const gate = vi.hoisted(() => {
  let open = () => {};
  return { ready: new Promise<void>((done) => (open = done)), open: () => open() };
});
vi.mock('./entry', async () => {
  await gate.ready;
  return import('./RichTextField');
});
const { RichTextField } = await import('./Lazy');

const host = document.body.appendChild(document.createElement('div'));
afterEach(() => act(() => render(null, host)));

it('keeps what is typed before the editor is there, and types it again in the editor', async () => {
  const seen: string[] = [];
  function Item() {
    const [value, set] = useState('');
    return <RichTextField label="Body" value={value} onChange={(html) => {
      seen.push(html);
      set(html);
    }} />;
  }
  await act(() => render(<Item />, host));
  const box = host.querySelector('textarea')!;
  box.focus();
  await act(() => {
    box.value = '## Tide & wind\n- low\nhigh';
    box.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  // Already kept, in case the tab closes now.
  expect(seen).toEqual(['<p>## Tide &amp; wind</p><p>- low</p><p>high</p>']);
  gate.open();
  await vi.waitFor(() => expect(host.querySelector('[contenteditable=true]')).not.toBeNull());
  await act(() => {});
  expect(seen.at(-1)).toBe('<h2>Tide &amp; wind</h2><ul><li>low</li><li>high</li></ul>');
  expect(host.querySelector('[contenteditable=true]')!.contains(document.activeElement)).toBe(true);
  expect(host.querySelector('textarea')).toBeNull();
});
