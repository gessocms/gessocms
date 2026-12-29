// @vitest-environment jsdom
import { render, type VNode } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import type { Node } from '../state/types';
import { changedBlocks, lostIn, tellLost } from './lost';
import { SaveStatus, type SaveView } from './SaveStatus';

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

it('shows whoever was not chosen a note, which stays until their version is back', async () => {
  rows = [row('v9')];
  const host = document.body.appendChild(document.createElement('div'));
  const nothing = () => {};
  const say = vi.fn(), back = vi.fn(async () => { throw new Error('No connection.'); });
  let note: VNode | undefined;
  const show = (next?: VNode) => {
    note = next;
    const view: SaveView = { noun: 'item', status: { kind: 'saved' }, offline: false, editable: true, people: [], note: '', waiting: 0, copy: () => '', sides: [], elsewhere: [], lost: note };
    act(() => render(<SaveStatus view={view} act={{ retry: nothing, keepMine: nothing, useTheirs: nothing, discard: nothing }} />, host));
  };
  await tellLost({ site: 's', id: 'i', only: ['body'], since: 50, back, show, say });
  const panel = () => host.querySelector('.save-panel[role=alert]');
  expect(panel()!.textContent).toContain('Bea kept their own version');
  const buttons = () => [...panel()!.querySelectorAll('button')];
  expect(buttons().map((one) => one.textContent)).toEqual(['Bring mine back', 'Use theirs']);
  buttons()[0]!.click();
  await vi.waitFor(() => expect(say).toHaveBeenCalledWith('No connection.'));
  expect(back).toHaveBeenCalledWith('v9', ['body']);
  expect(panel()).not.toBeNull();
  back.mockResolvedValue(undefined as never);
  buttons()[0]!.click();
  await vi.waitFor(() => expect(say).toHaveBeenLastCalledWith('Your version is back. The other one is in the history.'));
  expect(panel()).toBeNull();
  render(null, host);
  host.remove();
});
