import { expect, it } from 'vitest';
import { contrast, palette, READABLE } from './themeColors';

it('measures contrast like WCAG', () => {
  expect(contrast('#000000', '#ffffff')).toBeCloseTo(21, 1);
  expect(contrast('#767676', '#ffffff')).toBeCloseTo(4.54, 2);
  expect(contrast('#76', '#ffffff')).toBeNull();
});

it('works out the same colours as the published site', () => {
  // The same values as `the_editor_works_out_the_same_colours` in theme.rs.
  expect(palette({ ink: '#1a1916', paper: '#f6f3ee', accent: '#ffe600' })).toEqual({
    ink: '#1a1916',
    paper: '#f6f3ee',
    surface: '#ebe8e3',
    muted: '#676561',
    line: '#d3d0cb',
    accent: '#ffe600',
    'on-accent': '#1a1916',
    link: '#6c630e',
  });
  const plain = palette({ ink: '#18181b', paper: '#ffffff' });
  expect(plain.accent).toBe('#18181b');
  expect(contrast(plain['on-accent'], plain.accent)).toBeGreaterThan(READABLE);
});
