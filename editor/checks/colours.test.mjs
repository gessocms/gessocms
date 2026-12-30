import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '../src');
const all = readdirSync(src, { recursive: true });
const files = all
  .filter((file) => file.endsWith('.css'))
  .map((file) => ({ file, css: readFileSync(join(src, file), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '') }));
const tokens = files.find(({ file }) => file === 'tokens.css').css;

/** `--name: light-dark(a, b)` or one value for both. */
const colours = new Map();
for (const [, name, light, dark] of tokens.split('.rt--full')[0].matchAll(/--([\w-]+):\s*(?:light-dark\(\s*(#\w+),\s*(#\w+)\)|(?=#)(#\w+))/g)) if (light) colours.set(name, [light, dark]);

function luminance(hex) {
  const h = hex.length < 6 ? [...hex.slice(1, 4)].map((c) => c + c).join('') : hex.slice(1, 7);
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a, b) {
  const [x, y] = [luminance(a), luminance(b)].sort((m, n) => n - m);
  return (x + 0.05) / (y + 0.05);
}

describe('the colours of the editor', () => {
  it('are all in tokens.css', () => {
    const found = files
      .filter(({ css }) => css !== tokens)
      .flatMap(({ file, css }) => {
        const values = css.matchAll(/:\s*([^;{}]*(?:#[\da-f]{3,8}\b|\b(?:rgb|hsl)a?\(|(?<![\w-])(?:white|black)(?![\w-]))[^;{}]*)[;}]/gi);
        return Array.from(values, ([, value]) => `${file}: ${value}`);
      });
    expect(found).toEqual([]);
  });

  it('are all known where they are used', () => {
    expect(files.length).toBeGreaterThan(20);
    const names = new Set(files.flatMap(({ css }) => Array.from(css.matchAll(/--([\w-]+):/g), ([, name]) => name)));
    // Text in the editor has the styles that gesso-render gives to published text.
    names.add('rich-line');
    // Some are set from code, on the element that needs them.
    for (const file of all.filter((name) => /\.tsx?$/.test(name)))
      for (const [, name] of readFileSync(join(src, file), 'utf8').matchAll(/['"`{ ;]--([\w-]+)/g)) names.add(name);
    const missing = files.flatMap(({ file, css }) => Array.from(css.matchAll(/var\(--([\w-]+)\)/g), ([, name]) => (names.has(name) ? '' : `${file}: --${name}`)));
    expect(missing.filter(Boolean)).toEqual([]);
  });

  it.each(['light', 'dark'])('can be read in the %s look', (look) => {
    const at = look === 'light' ? 0 : 1;
    const of = (name) => colours.get(name)[at];
    const pairs = [
      ...['surface', 'bg', 'wash'].flatMap((under) => ['ink', 'muted', 'accent', 'good', 'warn', 'bad', 'plan'].map((text) => [text, under])),
      ['ink', 'wash-strong'], ['on-ink', 'ink'], ['on-ink', 'ink-hover'], ['accent', 'accent-wash'],
      ...['good', 'warn', 'bad', 'plan'].flatMap((tone) => [[tone, tone + '-wash'], ['ink', tone + '-wash']]),
    ];
    for (const [text, under] of pairs) expect(contrast(of(text), of(under)), `${text} on ${under}`).toBeGreaterThanOrEqual(4.5);
    expect(contrast(of('focus'), of('surface'))).toBeGreaterThanOrEqual(3);
    // Where a field begins and ends.
    for (const under of ['surface', 'bg']) expect(contrast(of('line-strong'), of(under)), `edge on ${under}`).toBeGreaterThanOrEqual(3);
  });

  it('can be read in both looks wherever one rule names the words and what is behind them', () => {
    const fixed = new Map(Array.from(tokens.split('.rt--full')[0].matchAll(/--([\w-]+):\s*(#\w+)\s*;/g), ([, name, colour]) => [name, [colour, colour]]));
    const known = new Map([...fixed, ...colours]);
    const poor = files.flatMap(({ file, css }) => Array.from(css.matchAll(/([^{}]+)\{([^{}]*)\}/g), ([, rule, body]) => {
      const [, text] = /(?:^|[;\s])color:\s*var\(--([\w-]+)\)/.exec(body) ?? [];
      const [, under] = /background(?:-color)?:\s*var\(--([\w-]+)\)/.exec(body) ?? [];
      if (!known.has(text) || !known.has(under)) return [];
      // A sign without words needs less.
      const enough = rule.trim() === '.plus' ? 3 : 4.5;
      return ['light', 'dark'].filter((_, at) => contrast(known.get(text)[at], known.get(under)[at]) < enough).map((look) => `${file}: ${rule.trim()} in the ${look} look`);
    }).flat());
    expect(poor).toEqual([]);
  });
});
