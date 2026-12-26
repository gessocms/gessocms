// @vitest-environment jsdom
import { render, type ComponentChild } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { Parts } from '../locations/Parts';
import { LiveSite } from '../pages/Site';

const host = document.createElement('div');
let hidden = false;
let asked = 0;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden);
  hidden = false;
  asked = 0;
  document.body.append(host);
});
afterEach(() => {
  render(null, host);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** Second by second: what a screen shows changes only at the end of each `act`. */
const pass = async (seconds: number) => {
  for (let i = 0; i < seconds; i++) await act(async () => void (await vi.advanceTimersByTimeAsync(1000)));
};

const site = { id: 's', name: 'Studio', publicUrl: null, effectiveUrl: null };
const screens: [string, ComponentChild, () => Response][] = [
  ['a location that nobody has saved', <Parts siteId="s" item="i" value={undefined} onChange={() => {}} disabled={false} />, () => Response.json({}, { status: 404 })],
  ['the state of the live site', <LiveSite site={site as never} />, () => Response.json({ state: 'ok' })],
];

it.each(screens)('%s asks again only while somebody can see it', async (_, screen, answer) => {
  vi.stubGlobal('fetch', async () => { asked++; return answer(); });
  await act(() => render(screen, host));
  await pass(25);
  expect(asked).toBeGreaterThan(2);
  hidden = true;
  asked = 0;
  await pass(60);
  expect(asked).toBe(0);
  hidden = false;
  await pass(25);
  expect(asked).toBeGreaterThan(1);
});
