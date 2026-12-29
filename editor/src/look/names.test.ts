import { describe, expect, it } from 'vitest';
import { firstName, names, styles, variables } from './merge';
import { cssOf, GROUPS, idFor, withOne, type Own } from './names';

const theme = { font: 'system', ink: '#1a1916', paper: '#f6f3ee', accent: '#ffe600', spacing: 0 };

describe('the names of a look', () => {
  it('has the names of every site, with what a site changed and added', () => {
    const own: Own = {
      colors: [{ id: 'muted', name: 'Quiet', value: '#555555' }, { id: 'sand', name: 'Sand', value: '#eeddcc' }],
      space: [{ id: 'l', name: 'Large', value: '28px' }],
    };
    const colors = names(own, 'colors', theme);
    expect(colors.find(({ id }) => id === 'link')).toMatchObject({ value: '#6c630e', css: 'var(--site-link)', builtIn: true, changed: false });
    expect(colors.find(({ id }) => id === 'muted')).toMatchObject({ name: 'Quiet', value: '#555555', changed: true });
    expect(colors.at(-1)).toMatchObject({ css: 'var(--site-c-sand)', builtIn: false });
    const all = variables(own, theme);
    expect(all).toMatchObject({ '--site-ink': '#1a1916', '--site-c-sand': '#eeddcc', '--site-space-l': '28px', '--site-text-lead': '1.3125rem' });
  });

  it('makes ids that a style can refer to', () => {
    expect(idFor('Warm sand', [])).toBe('warm-sand');
    expect(idFor('Été 2', ['ete-2'])).toBe('ete-2-2');
    expect(idFor('24', [])).toBe('own');
    expect(cssOf('type', 'lead', true)).toBe('var(--site-text-lead)');
  });

  it('knows every kind of name, and takes another name for one that every site has', () => {
    const own: Own = { shadow: [{ id: 'm', name: 'Lifted' }], colors: [{ id: 'ink', name: 'Night', dark: '#ffffff' }] };
    expect(names(own, 'shadow', theme).find(({ id }) => id === 'm')).toMatchObject({ name: 'Lifted', css: 'var(--site-shadow-m)', builtIn: true, changed: true });
    expect(names(own, 'shadow', theme).find(({ id }) => id === 'm')!.value).toContain('rgb(0 0 0 / 12%)');
    expect(names(own, 'colors', theme)[0]).toMatchObject({ name: 'Night', value: '#1a1916', dark: '#ffffff' });
    expect(firstName('shadow', 'm')).toBe('Shadow');
    for (const group of GROUPS) expect(names({}, group, theme).every(({ css }) => css.startsWith('var(--site-')), group).toBe(true);
  });

  it('stores only what differs from every site', () => {
    const one = withOne({}, 'space', 'wide', { id: 'wide', name: 'Wide', value: '128px' });
    const two = withOne(one, 'space', 'wide', { id: 'wide', name: 'Wide', value: '200px' });
    expect(two).toEqual({ space: [{ id: 'wide', name: 'Wide', value: '200px' }] });
    expect(withOne(two, 'space', 'wide', null)).toEqual({});
    expect(styles(two, 'buttons').map(({ id }) => id)).toEqual(['main', 'second', 'quiet']);
  });
});
