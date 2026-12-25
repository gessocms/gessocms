/** Sums in a field for a size: `24+8`, `100% / 3`, `(16 + 8) * 2`, and `+8` or `*2` for what it is now. */
import { formatNum, parseLength, UNITS, type Unit } from './style';

/** A number with its unit, or without one. */
type Size = [n: number, unit: string];

/** The size that a sum comes to. Nothing when it is no sum, or adds things that cannot be added. */
export function sum(text: string, unit: Unit, now = ''): string | null {
  const said = text.trim().toLowerCase().replace(/,(?=\d)/g, '.').replace(/[×x](?=\s*[\d(.])/g, '*').replace(/÷/g, '/').replace(/[−–]/g, '-');
  const all = (/^[+*/]/.test(said) ? now + said : said).match(/\d*\.?\d+|[a-z%]+|\S/g) ?? [];
  let i = 0;
  let wrong = false;
  const fail = (): Size => ((wrong = true), [0, '']);
  const value = (): Size => {
    const at = all[i++];
    if (at === '-') {
      const [n, u] = value();
      return [-n, u];
    }
    if (at === '(') {
      const inner = add();
      return all[i++] === ')' ? inner : fail();
    }
    if (!at || !/\d/.test(at)) return fail();
    const u = /^[a-z%]+$/.test(all[i] ?? '') ? all[i++]! : '';
    return u && !(UNITS as readonly string[]).includes(u) ? fail() : [Number(at), u];
  };
  const times = (): Size => {
    let left = value();
    while (all[i] === '*' || all[i] === '/') {
      const by = all[i++];
      const right = value();
      // Two sizes make no size, and a number is not divided by one.
      if (by === '*') left = left[1] && right[1] ? fail() : [left[0] * right[0], left[1] || right[1]];
      else left = right[1] || !right[0] ? fail() : [left[0] / right[0], left[1]];
    }
    return left;
  };
  const add = (): Size => {
    let left = times();
    while (all[i] === '+' || all[i] === '-') {
      const by = all[i++] === '+' ? 1 : -1;
      const right = times();
      const [a, b] = [left[1] || right[1], right[1] || left[1]];
      left = a === b ? [left[0] + by * right[0], a] : fail();
    }
    return left;
  };
  const [n, own] = add();
  if (wrong || i < all.length || !Number.isFinite(n)) return null;
  const out = formatNum(n) + (own || (unit === 'auto' ? 'px' : unit));
  return parseLength(out, unit) ? out : null;
}
