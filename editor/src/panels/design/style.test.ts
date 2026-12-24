import { describe, expect, it } from 'vitest';
import { fixturePage } from '../../api/fixtures';
import { findNode, isCssValue } from '../../state';
import { createStore } from '../../state/edits';
import { applyPatch } from '../../state/patch';
import {
  bumpLength,
  parseColor,
  parseLength,
  parseShadow,
  parseShorthand,
  readSides,
  serializeLength,
  serializeShadow,
  serializeShorthand,
  toColorInput,
  withUnit,
  unitOf,
  stepFor,
} from './style';

describe('parseLength / serializeLength', () => {
  it('round-trips px, rem, percent and auto', () => {
    expect(parseLength('16px')).toEqual({ n: 16, unit: 'px' });
    expect(parseLength('1.5rem')).toEqual({ n: 1.5, unit: 'rem' });
    expect(parseLength('50%')).toEqual({ n: 50, unit: '%' });
    expect(parseLength('auto')).toEqual({ n: null, unit: 'auto' });
    expect(parseLength('24')).toEqual({ n: 24, unit: 'px' });
    expect(serializeLength({ n: 16, unit: 'px' })).toBe('16px');
    expect(serializeLength({ n: null, unit: 'auto' })).toBe('auto');
    expect(parseLength('')).toBeNull();
    expect(parseLength('url(x)')).toBeNull();
  });

  it('preserves the line-height multiplier when typing and stepping', () => {
    expect(unitOf('1.1', '')).toBe('');
    expect(withUnit('1.4', '', '1.1')).toBe('1.4');
    expect(bumpLength('1.1', stepFor('', false), '')).toBe('1.2');
    expect(bumpLength('16px', 1, '')).toBe('17px');
  });

  it('reads the units starters use and a unit typed with the number', () => {
    expect(parseLength('-0.04em')).toEqual({ n: -0.04, unit: 'em' });
    expect(parseLength('70vh')).toEqual({ n: 70, unit: 'vh' });
    expect(bumpLength('-0.04em', stepFor('em', false), 'px')).toBe('-0.03em');
    expect(withUnit('2rem', 'px', '16px')).toBe('2rem');
  });

  it('bumps by unit step and keeps auto', () => {
    expect(bumpLength('16px', 1, 'px')).toBe('17px');
    expect(bumpLength('1rem', -0.1, 'rem')).toBe('0.9rem');
    expect(bumpLength('auto', 1, 'px')).toBe('auto');
  });

  it('withUnit switches unit and treats auto as a keyword', () => {
    expect(withUnit('16', 'rem', '16px')).toBe('16rem');
    expect(withUnit('', 'auto', '16px')).toBe('auto');
    expect(withUnit('8', 'px', '')).toBe('8px');
  });
});

describe('shorthand sides', () => {
  it('expands 1–4 value shorthands', () => {
    expect(parseShorthand('8px')).toEqual({ top: '8px', right: '8px', bottom: '8px', left: '8px' });
    expect(parseShorthand('8px 16px')).toEqual({
      top: '8px',
      right: '16px',
      bottom: '8px',
      left: '16px',
    });
    const wide = parseShorthand('clamp(56px, 9vw, max(104px, 2em)) var(--site-gutter)');
    expect([wide.top, wide.left]).toEqual(['clamp(56px, 9vw, max(104px, 2em))', 'var(--site-gutter)']);
    expect(parseShorthand('1px 2px 3px 4px')).toEqual({
      top: '1px',
      right: '2px',
      bottom: '3px',
      left: '4px',
    });
    expect(serializeShorthand({ top: '8px', right: '8px', bottom: '8px', left: '8px' })).toBe('8px');
    expect(serializeShorthand({ top: '8px', right: '16px', bottom: '8px', left: '16px' })).toBe(
      '8px 16px',
    );
  });

  it('reads numeric padding from a section as four equal sides', () => {
    const hero = fixturePage.root.children[0];
    expect(readSides(hero.props, 'padding')).toEqual({
      top: '64px',
      right: '64px',
      bottom: '64px',
      left: '64px',
    });
  });
});

describe('color and shadow', () => {
  it('accepts hex, rgb and named colors', () => {
    expect(parseColor('#fff')).toBe('#fff');
    expect(parseColor('#112233')).toBe('#112233');
    expect(parseColor('rgb(0, 0, 0)')).toBe('rgb(0, 0, 0)');
    expect(parseColor('transparent')).toBe('transparent');
    expect(parseColor('url(x)')).toBeNull();
    expect(parseColor('var(--site-accent)')).toBe('var(--site-accent)');
    expect(parseColor('warm sand ', [{ name: 'Warm sand', value: '#eeddcc', css: 'var(--site-c-sand)' }])).toBe('var(--site-c-sand)');
    expect(parseColor('warm sand')).toBeNull();
    expect(parseColor('var(--other)')).toBeNull();
    expect(toColorInput('#abc')).toBe('#aabbcc');
  });

  it('round-trips a box-shadow', () => {
    const raw = 'inset 0 4px 12px 0 #000000';
    const s = parseShadow(raw);
    expect(s).toMatchObject({ inset: true, x: '0', y: '4px', blur: '12px', spread: '0' });
    expect(s ? serializeShadow(s) : '').toBe(raw);
    expect(parseShadow('none')).toBeNull();
  });
});

describe('css sanitization', () => {
  it('rejects url(), expression and declaration breakout', () => {
    expect(isCssValue('url(https://x)')).toBe(false);
    expect(isCssValue('red;position:fixed')).toBe(false);
    expect(isCssValue('24px')).toBe(true);
    expect(isCssValue('system-ui, sans-serif')).toBe(true);
  });
});

describe('style patches', () => {
  it('sets font-size on a heading as one undoable patch', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    s.apply([{ op: 'set_style', id: 'hero-title', prop: 'font-size', value: '32px' }]);
    expect(findNode(s.getState().page!.root, 'hero-title')?.style).toMatchObject({
      'font-size': '32px',
    });
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.style).not.toMatchObject({
      'font-size': '32px',
    });
  });

  it('rejects a style value that injects url()', () => {
    expect(() =>
      applyPatch(fixturePage.root, [
        { op: 'set_style', id: 'hero-title', prop: 'background-color', value: 'url(https://evil)' },
      ]),
    ).toThrow();
  });

  it('replaces a section padding shorthand with longhands in one patch', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    s.apply([
      { op: 'unset', id: 'hero', prop: 'padding' },
      { op: 'set_style', id: 'hero', prop: 'padding-top', value: '64px' },
      { op: 'set_style', id: 'hero', prop: 'padding-right', value: '64px' },
      { op: 'set_style', id: 'hero', prop: 'padding-bottom', value: '64px' },
      { op: 'set_style', id: 'hero', prop: 'padding-left', value: '64px' },
    ]);
    expect(findNode(s.getState().page!.root, 'hero')?.style).toMatchObject({
      'padding-top': '64px',
      'padding-right': '64px',
    });
    s.undo();
    const hero = findNode(s.getState().page!.root, 'hero');
    expect(hero && Reflect.get(hero.props, 'padding')).toBe(64);
  });
});
