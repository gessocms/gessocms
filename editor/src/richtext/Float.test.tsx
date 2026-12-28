// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import { Float } from './Float';

const host = document.body.appendChild(document.createElement('div'));
afterEach(() => {
  render(null, host);
  vi.restoreAllMocks();
});

/** Where a panel of 500 by 40 stands beside a picture of 200 by 200. */
async function place(left: number, inside?: () => DOMRect) {
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 500, 40));
  await act(() => render(<Float at={() => new DOMRect(left, 300, 200, 200)} side="bottom" inside={inside}>Tools</Float>, host));
  const { style } = host.querySelector<HTMLElement>('.rt-float')!;
  return [style.left, style.top];
}

it('stays over the text it belongs to, and not over the menu beside it', async () => {
  vi.stubGlobal('innerWidth', 1440);
  vi.stubGlobal('innerHeight', 900);
  const text = () => new DOMRect(306, 100, 680, 700);
  expect(await place(320)).toEqual(['170px', '508px']);
  expect(await place(320, text)).toEqual(['306px', '508px']);
  expect(await place(780, text)).toEqual(['486px', '508px']);
  // Wider than the text: from where the text begins.
  expect(await place(320, () => new DOMRect(306, 100, 300, 700))).toEqual(['306px', '508px']);
  vi.unstubAllGlobals();
});
