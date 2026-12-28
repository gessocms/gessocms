import { describe, expect, it } from 'vitest';
import { chunks } from './chunks';
import { stateOf } from './state';

describe('chunks', () => {
  const text = (length: number, letter = 'a') => ({ text: letter.repeat(length) });

  it('keeps the order and asks for no more at once than the server takes', () => {
    const texts = Array.from({ length: 130 }, (_, at) => ({ text: `Text ${at}` }));
    expect(chunks(texts).map((some) => some.length)).toEqual([60, 60, 10]);
    expect(chunks(texts).flat()).toEqual(texts);
    expect(chunks([])).toEqual([]);
  });

  it('counts bytes and not letters', () => {
    expect(chunks([text(20_000), text(20_000), text(1)]).map((some) => some.length)).toEqual([2, 1]);
    expect(chunks([text(15_000, 'ã'), text(15_000, 'ã')]).map((some) => some.length)).toEqual([1, 1]);
    // It never fits, and does not keep the others from being asked for.
    expect(chunks([text(50_000), text(5)])).toEqual([[text(5)]]);
  });
});

describe('stateOf', () => {
  const at = { own: {}, texts: 12, missing: 0, outdated: 0, state: 'done' as const };

  it('says how far a translation is', () => {
    expect(stateOf({ ...at, own: null, state: 'missing' })).toEqual({ tone: 'plain', words: 'Not translated' });
    expect(stateOf(at)).toEqual({ tone: 'good', words: 'Translated' });
    expect(stateOf({ ...at, state: 'missing', missing: 3, outdated: 1 }).words).toBe('3 of 12 texts to translate');
    expect(stateOf({ ...at, state: 'outdated', outdated: 1 }).words).toBe('1 text changed');
    expect(stateOf({ ...at, state: 'outdated', outdated: 2 }).words).toBe('2 texts changed');
    expect(stateOf({ ...at, state: 'outdated' }).words).toBe('The original looks different');
    expect(stateOf({ ...at, state: 'outdated', lacking: 3 })).toEqual({ tone: 'warn', words: 'Not everything is in it' });
  });
});
