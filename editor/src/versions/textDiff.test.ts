import { describe, expect, it } from 'vitest';
import { shorten, textDiff } from './textDiff';

const shown = (before: string, after: string) =>
  textDiff(before, after)
    .map(({ kind, text }) => (kind === 'same' ? text : kind === 'was' ? `[-${text}-]` : `{+${text}+}`))
    .join('');

describe('the difference between two texts', () => {
  it('marks each edit where it is', () => {
    expect(shown('The quick fox sleeps today.', 'The slow fox sleeps tomorrow.')).toBe(
      'The [-quick-]{+slow+} fox sleeps [-today.-]{+tomorrow.+}',
    );
  });

  it('keeps neighbouring words together', () => {
    expect(shown('Meet us at noon', 'Meet them on Friday noon')).toBe('Meet [-us at-]{+them on Friday+} noon');
  });

  it('says what came and went', () => {
    expect(shown('', 'New')).toBe('{+New+}');
    expect(shown('Gone', '')).toBe('[-Gone-]');
    expect(shown('Same', 'Same')).toBe('Same');
  });

  it('gives back both texts whole', () => {
    const [a, b] = ['one two\nthree  four five', 'zero two\nthree four six five'];
    const parts = textDiff(a, b);
    expect(parts.filter((p) => p.kind !== 'now').map((p) => p.text).join('')).toBe(a);
    expect(parts.filter((p) => p.kind !== 'was').map((p) => p.text).join('')).toBe(b);
  });

  it('is quick for a long article that was written anew', () => {
    const article = (word: string) => Array.from({ length: 20_000 }, (_, i) => word + i).join(' ');
    const start = performance.now();
    expect(textDiff(article('a'), article('b')).filter((p) => p.kind !== 'same').length).toBe(2);
    expect(performance.now() - start).toBeLessThan(500);
  });

  it('leaves out what did not change far from an edit', () => {
    const long = 'word '.repeat(400);
    const parts = shorten(textDiff(long + 'old ' + long, long + 'new ' + long));
    expect(parts.map((p) => p.text).join('').length).toBeLessThan(400);
    expect(parts[0].text.startsWith('…')).toBe(true);
    expect(parts.at(-1)!.text.endsWith('…')).toBe(true);
  });
});
