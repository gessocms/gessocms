import { expect, test } from 'vitest';
import { SCREENS } from '../../plugins/screens';
import { missing, screenOf } from './ahead';
import { SETTINGS_SCREENS, SITE_SCREENS } from './tabs';

test('the address of a menu entry says which files its screen has', () => {
  expect(screenOf('?tab=Media')).toBe('tab:Media');
  expect(screenOf('?tab=Site%20settings')).toBe('tab:Site settings');
  expect(screenOf('?collection=01A')).toBe('collection');
  expect(screenOf('')).toBe('tab:Overview');
  const known = [...SITE_SCREENS, ...SETTINGS_SCREENS].map((name) => `tab:${name}`);
  for (const screen of Object.keys(SCREENS).filter((name) => name.startsWith('tab:'))) expect(known).toContain(screen);
});

test('a file is fetched once, and not when the page has it', () => {
  const all = { a: { scripts: ['/x.js', '/y.js'], styles: ['/x.css'] }, b: { scripts: ['/y.js'], styles: ['/z.css'] } };
  expect(missing(all, ['a', 'b', 'gone'], (url) => url === '/x.js')).toEqual(['/y.js', '/x.css', '/z.css']);
});
