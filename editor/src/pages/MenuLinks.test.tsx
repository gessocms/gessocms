// @vitest-environment jsdom
import { render } from 'preact';
import { useState } from 'preact/hooks';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import type { Data } from './Appearance';
import { MenuLinks } from './MenuLinks';

vi.mock('../richtext/LinkPicker', () => ({ LinkPicker: ({ onType }: { onType: () => void }) => <button class="type" onClick={onType} /> }));

const host = document.createElement('div');
afterEach(() => render(null, host));

it('puts the cursor into a new entry once, and never takes it out of a field that somebody types in', async () => {
  document.body.append(host);
  function Page() {
    const [draft, change] = useState({ links: [{ label: 'Home', href: '/', depth: 0 }] } as unknown as Data);
    return <MenuLinks draft={draft} change={change} errors={{ at: () => ({}), note: () => null } as never} goal={() => ({ props: {}, note: null })} />;
  }
  await act(() => render(<Page />, host));
  const fields = () => [...host.querySelectorAll<HTMLInputElement>('.menu-links > li:last-child input')];
  await act(() => host.querySelector<HTMLElement>('.ap-part > button')!.click());
  await vi.waitFor(() => expect(host.querySelector('.type')).not.toBeNull());
  await act(() => host.querySelector<HTMLElement>('.type')!.click());
  await vi.waitFor(() => expect(document.activeElement).toBe(fields()[0]));
  expect(host.querySelectorAll('.menu-links > li')).toHaveLength(2);
  const address = fields()[1]!;
  await act(() => {
    address.focus();
    address.value = '/';
    address.dispatchEvent(new Event('input', { bubbles: true }));
  });
  expect(document.activeElement).toBe(fields()[1]);
});
