// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import type { Node } from '../state/types';
import { changedBlocks, lostIn } from './lost';

let rows: object[];
beforeEach(() => {
  globalThis.__gesso!.user = 'marta';
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ versions: rows })));
});
afterEach(() => vi.unstubAllGlobals());
const row = (id: string, more = {}) => ({ id, name: 'Not chosen when two people changed the same', created_by: 'marta', created_at: 100, decided_by: 'Bea', ...more });

it('tells the author once, and nobody else', async () => {
  rows = [{ id: 'hour', created_by: 'bea', created_at: 101 }, row('v1')];
  expect(await lostIn('/v', ['body'], 50)).toEqual({ version: 'v1', by: 'Bea', only: ['body'] });
  expect(await lostIn('/v', ['body'], 50)).toBeUndefined();
  rows = [row('v2', { created_by: 'bea', decided_by: 'Marta' })];
  expect(await lostIn('/v', ['body'], 50)).toBeUndefined();
  // Marta chose the other one herself.
  rows = [row('v3', { decided_by: undefined })];
  expect(await lostIn('/v', ['body'], 50)).toBeUndefined();
  // Long before the item was opened.
  rows = [row('v4', { created_at: 10 })];
  expect(await lostIn('/v', ['body'], 50)).toBeUndefined();
});

it('asks nothing while nothing else changed', async () => {
  await lostIn('/v', [], 0);
  expect(fetch).not.toHaveBeenCalled();
});

it('names the blocks that differ in themselves', () => {
  const text = (id: string, text: string) => ({ id, kind: 'text', props: { text }, children: [] });
  const page = (...children: object[]) => ({ id: 'p', kind: 'page', props: {}, children }) as unknown as Node;
  expect(changedBlocks(page(text('a', 'A'), text('b', 'B'), text('c', 'C')), page(text('b', 'B'), text('a', 'Another'), text('d', 'D')))).toEqual(['a']);
});
