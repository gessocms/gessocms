import { afterEach, expect, it, vi } from 'vitest';
import { toLocal } from '../collections/zones';
import { asLive, edited, NEW } from '../state/standing';
import { knowZone, plannedText, siteZone, zonePlace } from './siteZone';
import { besideIt, shortState, stateLine, tone, waits } from './standing';

const LIVE = { ...NEW, public: true };
const at = '2027-05-07T08:00:00.000Z';
afterEach(() => knowZone(null));

it('knows when nothing is left to publish', () => {
  expect(asLive(LIVE)).toBe(true);
  for (const more of [{ ...LIVE, pending: 'changes' as const }, NEW, undefined]) expect(asLive(more)).toBe(false);
});

it('says in one sentence what visitors see and what waits', () => {
  const when = plannedText(at);
  expect(stateLine(NEW)).toBe('Draft');
  expect(stateLine({ ...NEW, pending: 'planned', goesLiveAt: at })).toBe(`Scheduled: ${when}`);
  expect(stateLine(LIVE)).toBe('Live');
  expect(stateLine({ ...LIVE, pending: 'changes' })).toBe('Live. Changes not published');
  expect(shortState({ ...LIVE, pending: 'changes' })).toBe('Changes not published');
  expect(shortState(LIVE)).toBe('Live');
  // One line in the bar of a phone. The panel has the hour.
  for (const base of [NEW, LIVE]) expect(shortState({ ...base, pending: 'planned', goesLiveAt: at, olderPlan: true })).toBe('Scheduled: May 7');
  expect(stateLine({ ...LIVE, pending: 'planned', goesLiveAt: at })).toBe(`Live. Changes go online ${when}`);
  // The plan holds an older text than the draft.
  const older = { pending: 'planned', goesLiveAt: at, olderPlan: true } as const;
  expect(stateLine({ ...NEW, ...older })).toBe(`Scheduled: ${when}, without later edits`);
  expect(stateLine({ ...LIVE, ...older })).toBe(`Live. Changes go online ${when}, without later edits`);
  expect(stateLine(edited({ ...LIVE, pending: 'planned', goesLiveAt: at }))).toContain('without later edits');
});

it('never says a review instead of what visitors see', () => {
  const page = { ...LIVE, pending: 'changes' as const, review: 'in_review' as const, unreadBy: 'Claude' };
  expect(stateLine(page)).toBe('Live. Changes not published');
  expect(besideIt(page)).toEqual(['Waiting for review', 'Made by Claude, not read yet']);
  expect(besideIt(NEW)).toEqual([]);
});

it('knows whether there is something to publish', () => {
  expect([NEW, LIVE, { ...LIVE, pending: 'changes' as const }, { ...LIVE, pending: 'planned' as const }].map(waits)).toEqual([true, false, true, true]);
  expect([NEW, LIVE, { ...LIVE, pending: 'changes' as const }, { ...NEW, pending: 'planned' as const }].map(tone)).toEqual(['draft', 'published', 'changed', 'scheduled']);
});

it('tells a moment on the clock of the site, and names it where the two differ', () => {
  knowZone('Asia/Tokyo');
  expect(siteZone()).toBe('Asia/Tokyo');
  const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const text = plannedText(at);
  expect(text).toContain(new Intl.DateTimeFormat(undefined, { timeZone: 'Asia/Tokyo', timeStyle: 'short' }).format(Date.parse(at)));
  expect(text.endsWith(' Tokyo time')).toBe(toLocal(at, here) !== toLocal(at, 'Asia/Tokyo'));
  expect(plannedText(at, true)).toMatch(/ Tokyo time$/);
  expect(plannedText('soon')).toBe('soon');
});

it('keeps the clock that visitors read while nobody chose a zone', () => {
  knowZone(null);
  expect(siteZone()).toBe('UTC');
  expect(plannedText(at, true)).toMatch(/ UTC$/);
});

it('calls a zone by its place', () => {
  expect(zonePlace('America/Argentina/Buenos_Aires')).toBe('Buenos Aires time');
  expect(zonePlace('America/Sao_Paulo')).toBe('São Paulo time');
  expect(zonePlace('UTC')).toBe('UTC');
});

it('asks for the zone once, and again after a failure', async () => {
  vi.resetModules();
  const { loadZone, siteZone: zone } = await import('./siteZone');
  const fetch = vi.fn(async () => new Response('{}', { status: 500 }));
  vi.stubGlobal('fetch', fetch);
  vi.stubGlobal('document', { cookie: '' });
  await loadZone();
  fetch.mockImplementation(async () => Response.json({ sites: [{ timeZone: 'Asia/Tokyo' }] }));
  await Promise.all([loadZone(), loadZone()]);
  await loadZone();
  expect(zone()).toBe('Asia/Tokyo');
  expect(fetch).toHaveBeenCalledTimes(2);
  vi.unstubAllGlobals();
});
