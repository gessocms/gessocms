import { expect, it, vi } from 'vitest';

vi.mock('virtual:look-words', () => ({ default: { Text: 'Texto', Small: 'Pequeno', Heading: 'Título' } }));

const { called, inOwn } = await import('./called');
const { names, stored, styles } = await import('./merge');
const theme = { ink: '#111111', paper: '#ffffff', spacing: 24, font: 'system' } as Parameters<typeof names>[2];

it('shows the names every site has in the language of the editor', () => {
  expect(called('Text')).toBe('Texto');
  expect(called('constructor')).toBe('constructor');
  expect(names({}, 'colors', theme)[0].name).toBe('Texto');
  expect(styles({}, 'text').find(({ id }) => id === 'heading')?.name).toBe('Título');
});

it('leaves a name that somebody gave as it is', () => {
  const own = { colors: [{ id: 'mine', name: 'Text', value: '#123456' }], space: [{ id: 's', name: 'Tight', value: '4px' }] };
  expect(names(own, 'colors', theme).at(-1)).toMatchObject({ id: 'mine', name: 'Text' });
  expect(names(own, 'space', theme).find(({ id }) => id === 's')?.name).toBe('Tight');
  expect(inOwn([{ name: 'Text', builtIn: false }])[0].name).toBe('Text');
});

it('stores the English name, for people who work in another language', () => {
  expect(stored('space', 's', 'Pequeno')).toBe('Small');
  expect(stored('space', 's', 'Tight')).toBe('Tight');
  expect(stored('colors', 'mine', 'Texto')).toBe('Texto');
  expect(stored('text', 'heading', 'Título')).toBe('Heading');
});
