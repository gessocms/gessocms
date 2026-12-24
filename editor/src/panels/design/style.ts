import { t } from '../../words';

/** Length units the Design tab can emit. */
export type Unit = '' | 'px' | '%' | 'rem' | 'em' | 'vh' | 'vw' | 'auto';

export interface Length {
  n: number | null;
  unit: Unit;
}

export const UNITS: readonly Unit[] = ['px', '%', 'rem', 'em', 'vh', 'vw', 'auto'];

const LENGTH_RE = /^(-?\d*\.?\d+)(px|%|rem|em|vh|vw)$/;
const NUM_RE = /^-?\d*\.?\d+$/;

export function parseLength(raw: string, bare: Unit = 'px'): Length | null {
  const s = raw.trim().toLowerCase();
  if (!s) return null;
  if (s === 'auto') return { n: null, unit: 'auto' };
  if (NUM_RE.test(s)) {
    const n = Number(s);
    return Number.isFinite(n) ? { n, unit: bare === '' ? '' : 'px' } : null;
  }
  const m = LENGTH_RE.exec(s);
  if (!m) return null;
  const n = Number(m[1]);
  return Number.isFinite(n) ? { n, unit: m[2] as Unit } : null;
}

export function serializeLength(len: Length | null): string {
  if (!len) return '';
  if (len.unit === 'auto') return 'auto';
  if (len.n === null) return '';
  const n = formatNum(len.n);
  return n + len.unit;
}

export function formatNum(n: number): string {
  if (!Number.isFinite(n)) return '0';
  const r = Math.round(n * 1000) / 1000;
  return String(r);
}

export function stepFor(unit: Unit, shift: boolean): number {
  const base = unit === 'em' ? 0.01 : unit === 'rem' || unit === '' ? 0.1 : 1;
  return shift ? base * 10 : base;
}

export function bumpLength(raw: string, delta: number, fallback: Unit): string {
  const len = parseLength(raw, fallback) ?? { n: 0, unit: fallback === 'auto' ? 'px' : fallback };
  if (len.unit === 'auto') return 'auto';
  const n = (len.n ?? 0) + delta;
  return serializeLength({ n, unit: len.unit });
}

const HEX = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const RGB = /^rgba?\(\s*[\d.%+\-/\s,]+\)$/i;
const HSL = /^hsla?\(\s*[\d.%+\-/\s,]+\)$/i;
const NAMED = /^(inherit|transparent|currentcolor|black|white)$/i;

/** Colors that follow the site theme. People see the label, the page stores the value. */
export const THEME_COLORS = [
  ['ink', t('panels.design.style.theme_text')],
  ['paper', t('panels.design.style.theme_paper')],
  ['accent', t('panels.design.style.theme_accent')],
  ['on-accent', t('panels.design.style.text_on_accent')],
  ['link', t('panels.design.style.theme_link')],
  ['muted', t('panels.design.style.theme_muted_text')],
  ['surface', t('panels.design.style.theme_surface')],
  ['line', t('panels.design.style.theme_line')],
].map(([name, label]) => ({ name, label, value: `var(--site-${name})` }));

export const themeColor = (raw: string) => {
  const s = raw.trim().toLowerCase();
  return THEME_COLORS.find((c) => c.value === s || c.label.toLowerCase() === s);
};

export function parseColor(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
  const theme = themeColor(s);
  if (theme) return theme.value;
  if (HEX.test(s) || RGB.test(s) || HSL.test(s) || NAMED.test(s)) return s;
  return null;
}

/** Native `<input type="color">` needs #rrggbb. */
export function toColorInput(raw: string): string {
  const s = raw.trim();
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(s);
  if (!m) return '#000000';
  const h = m[1];
  if (h.length === 3) {
    return ('#' + h[0] + h[0] + h[1] + h[1] + h[2] + h[2]).toLowerCase();
  }
  return ('#' + h).toLowerCase();
}

export interface Shadow {
  inset: boolean;
  x: string;
  y: string;
  blur: string;
  spread: string;
  color: string;
}

export function parseShadow(raw: string): Shadow | null {
  const s = raw.trim();
  if (!s || s === 'none') return null;
  let rest = s;
  let inset = false;
  if (rest.startsWith('inset ')) {
    inset = true;
    rest = rest.slice(6).trim();
  }
  const parts = rest.split(/\s+/);
  if (parts.length < 2) return null;
  const lens: string[] = [];
  let i = 0;
  while (i < parts.length && i < 4 && parseLength(parts[i])) {
    lens.push(parts[i]);
    i += 1;
  }
  if (lens.length < 2) return null;
  const color = parts.slice(i).join(' ');
  return {
    inset,
    x: lens[0] ?? '0',
    y: lens[1] ?? '0',
    blur: lens[2] ?? '0',
    spread: lens[3] ?? '0',
    color,
  };
}

export function serializeShadow(s: Shadow): string {
  const x = parseLength(s.x) ? s.x.trim() : '0';
  const y = parseLength(s.y) ? s.y.trim() : '0';
  const blur = parseLength(s.blur) ? s.blur.trim() : '0';
  const spread = parseLength(s.spread) ? s.spread.trim() : '0';
  const color = parseColor(s.color) ?? '';
  const body = [x, y, blur, spread, color].filter(Boolean).join(' ');
  return (s.inset ? 'inset ' : '') + body;
}

export type Side = 'top' | 'right' | 'bottom' | 'left';
export const SIDES: readonly Side[] = ['top', 'right', 'bottom', 'left'];

export interface Sides {
  top: string;
  right: string;
  bottom: string;
  left: string;
}

export function emptySides(): Sides {
  return { top: '', right: '', bottom: '', left: '' };
}

export function sidesEqual(s: Sides): boolean {
  return s.top === s.right && s.right === s.bottom && s.bottom === s.left;
}

/** Parts between spaces, leaving `clamp(1px, 2vw, 3px)` whole. */
const partsOf = (s: string): string[] => s.match(/(?:[^\s()]|\((?:[^()]|\([^()]*\))*\))+/g) ?? [];

/** Parse a CSS margin/padding shorthand into four sides. */
export function parseShorthand(raw: string): Sides {
  const empty = emptySides();
  const s = raw.trim();
  if (!s || s === 'auto') return { top: s, right: s, bottom: s, left: s };
  const parts = partsOf(s);
  if (parts.length === 1) return { top: parts[0], right: parts[0], bottom: parts[0], left: parts[0] };
  if (parts.length === 2) return { top: parts[0], right: parts[1], bottom: parts[0], left: parts[1] };
  if (parts.length === 3) return { top: parts[0], right: parts[1], bottom: parts[2], left: parts[1] };
  if (parts.length >= 4) return { top: parts[0], right: parts[1], bottom: parts[2], left: parts[3] };
  return empty;
}

export function serializeShorthand(s: Sides): string {
  if (!s.top && !s.right && !s.bottom && !s.left) return '';
  if (sidesEqual(s)) return s.top;
  if (s.top === s.bottom && s.right === s.left) return `${s.top} ${s.right}`;
  if (s.right === s.left) return `${s.top} ${s.right} ${s.bottom}`;
  return `${s.top} ${s.right} ${s.bottom} ${s.left}`;
}

export function readProp(props: object, key: string): string {
  if (!Object.hasOwn(props, key)) return '';
  const v = Reflect.get(props, key);
  if (typeof v === 'string') return v;
  if (typeof v === 'number' && Number.isFinite(v)) return `${v}px`;
  return '';
}

export function readSides(props: object, kind: 'padding' | 'margin'): Sides {
  const sides = parseShorthand(readProp(props, kind));
  for (const side of SIDES) sides[side] = readProp(props, `${kind}-${side}`) || sides[side];
  return sides;
}

export function unitOf(raw: string, fallback: Unit = 'px'): Unit {
  const len = parseLength(raw, fallback);
  if (!len) return fallback;
  return len.unit;
}

export function numOf(raw: string): string {
  const len = parseLength(raw);
  if (!len || len.unit === 'auto' || len.n === null) return '';
  return formatNum(len.n);
}

export function withUnit(n: string, unit: Unit, prev: string): string {
  if (unit === 'auto') return 'auto';
  if (!n.trim()) return '';
  const typed = LENGTH_RE.test(n.trim().toLowerCase()) ? n : n.trim() + unit;
  const parsed = parseLength(typed, unit);
  if (parsed) return serializeLength(parsed);
  const fromPrev = parseLength(prev);
  const num = Number(n);
  if (Number.isFinite(num)) return serializeLength({ n: num, unit });
  if (fromPrev) return serializeLength({ n: fromPrev.n, unit });
  return '';
}

