// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { SaveStatus, type SaveView } from './SaveStatus';
import type { Status } from './queue';

let host: HTMLElement;
beforeEach(() => { host = document.body.appendChild(document.createElement('div')); });
afterEach(() => { render(null, host); host.remove(); });

const retry = vi.fn();
const nothing = () => {};
const show = (status: Status) => {
  const view: SaveView = {
    noun: 'page', status, offline: false, editable: true, people: [], note: '', waiting: 1, copy: () => '', sides: [], elsewhere: [],
  };
  act(() => render(<SaveStatus view={view} act={{ retry, keepMine: nothing, useTheirs: nothing, discard: nothing }} />, host));
};
const panel = () => host.querySelector('.save-panel');
const buttons = () => [...panel()!.querySelectorAll('button, a')].map((b) => b.textContent);

it('says why there is no room and offers to try again, not to throw away', () => {
  show({ kind: 'waiting', offline: false });
  expect(panel()).toBeNull();
  show({ kind: 'waiting', offline: false, why: 'The disk is full.' });
  expect(panel()!.textContent).toContain('The disk is full.');
  expect(host.textContent).toContain('Not saved, will retry');
  expect(buttons()).toEqual(['Retry', 'Copy mine']);
  act(() => panel()!.querySelector('button')!.click());
  expect(retry).toHaveBeenCalledOnce();
});

it('leads back into a demo that started over', () => {
  show({ kind: 'stopped', problem: { reason: 'signin', message: 'The demo starts over every hour.', over: true } });
  expect(buttons()[0]).toBe('Open the demo');
  show({ kind: 'stopped', problem: { reason: 'signin', message: 'You are signed out.' } });
  expect(buttons()[0]).toBe('Sign in');
});

it('tells whoever was not chosen, and has one button to get it back', () => {
  const bringBack = vi.fn(), letGo = vi.fn();
  const view: SaveView = { noun: 'item', status: { kind: 'saved' }, offline: false, editable: true, people: [], note: '', waiting: 0, copy: () => '', sides: [], elsewhere: [], lostTo: 'Bea' };
  act(() => render(<SaveStatus view={view} act={{ retry, keepMine: nothing, useTheirs: nothing, discard: nothing, bringBack, letGo }} />, host));
  expect(panel()!.getAttribute('role')).toBe('alert');
  expect(panel()!.textContent).toContain('Bea kept their own version');
  expect(buttons()).toEqual(['Bring mine back', 'Use theirs']);
  act(() => panel()!.querySelector('button')!.click());
  expect(bringBack).toHaveBeenCalledOnce();
});
