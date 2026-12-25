// @vitest-environment jsdom
import { expect, it } from 'vitest';
import { keysText } from '../actions/keys';
import { combo, ours } from './keys';

const key = (init: KeyboardEventInit) => new KeyboardEvent('keydown', init);

it('names a combination alike on every system and keyboard', () => {
  expect(combo(key({ key: 'g', metaKey: true }))).toBe('mod+g');
  expect(combo(key({ key: 'G', ctrlKey: true, shiftKey: true }))).toBe('mod+shift+g');
  // With Alt, a Mac writes another letter.
  expect(combo(key({ key: 'ç', code: 'KeyC', metaKey: true, altKey: true }))).toBe('mod+alt+c');
  expect(combo(key({ key: '?', shiftKey: true }))).toBe('?');
  expect(combo(key({ key: '/', shiftKey: true }))).toBe('/');
  expect(combo(key({ key: 'ArrowDown', shiftKey: true }))).toBe('shift+arrowdown');
});

it('leaves a field its letters, and what is for Build to whoever builds', () => {
  expect(ours(key({ key: '?' }), 'field', true)).toBeUndefined();
  expect(ours(key({ key: 'k', metaKey: true }), 'field', false)).toBe('mod+k');
  expect(ours(key({ key: 'g', metaKey: true }), 'page', false)).toBeUndefined();
  expect(ours(key({ key: 'g', metaKey: true }), 'page', true)).toBe('mod+g');
  expect(ours(key({ key: 'Delete' }), 'page', true)).toBeUndefined();
  expect(ours(key({ key: 'Delete' }), 'layer', true)).toBe('delete');
});

it('writes keys as they are printed', () => {
  expect(keysText('mod+alt+c', true)).toBe('⌘⌥C');
  expect(keysText('mod+alt+c', false)).toBe('Ctrl+Alt+C');
  expect(keysText('+', false)).toBe('+');
  expect(keysText('shift+arrowup', false)).toBe('Shift+↑');
});
