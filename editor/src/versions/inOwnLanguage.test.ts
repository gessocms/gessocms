import { expect, it, vi } from 'vitest';

vi.mock('virtual:style-words', () => ({ default: { 'Font size': 'Tamanho do texto', Color: 'Cor' } }));
vi.mock('virtual:look-words', () => ({ default: { Accent: 'Destaque' } }));

const { styleName } = await import('./describe');
const { describeParts } = await import('../suggest/model');

it('says each style by its name in the language of the editor', () => {
  expect(styleName('font-size')).toBe('Tamanho do texto');
  expect(styleName('dark:color')).toBe('Cor in dark mode');
  expect(styleName('min-width')).toBe('Min width');
});

it('says a color of the site by its name, in dark mode too, and leaves the name that somebody gave', () => {
  const what = (name: string, title: string) => describeParts([{ kind: 'design', name, title, before: null, after: '#111111' }])[0]!.what;
  expect(what('color.accent', 'Accent')).toBe('Destaque');
  expect(what('dark.accent', 'Accent, in dark mode')).toBe('Destaque, in dark mode');
  expect(what('color.mine', 'Sea')).toBe('Sea');
});
