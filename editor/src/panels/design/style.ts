/** Length units the Design tab can emit. */
export type Unit = 'px' | '%' | 'rem' | 'auto';

export interface Length {
  n: number | null;
  unit: Unit;
}

export const UNITS: readonly Unit[] = ['px', '%', 'rem', 'auto'];

const UNIT_RE = /^(px|%|rem)$/;
const NUM_RE = /^-?\d*\.?\d+$/;

export function parseLength(raw: string): Length | null {
  const s = raw.trim().toLowerCase();
  if (!s) return null;
  if (s === 'auto') return { n: null, unit: 'auto' };
  if (NUM_RE.test(s)) {
    const n = Number(s);
    return Number.isFinite(n) ? { n, unit: 'px' } : null;
  }
  const m = /^(-?\d*\.?\d+)(px|%|rem)$/.exec(s);
  if (!m) return null;
  const n = Number(m[1]);
  if (!Number.isFinite(n)) return null;
  const unit = m[2];
  if (unit !== 'px' && unit !== '%' && unit !== 'rem') return null;
  return { n, unit };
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
  const base = unit === 'rem' ? 0.1 : 1;
  return shift ? base * 10 : base;
}

export function bumpLength(raw: string, delta: number, fallback: Unit): string {
  const len = parseLength(raw) ?? { n: 0, unit: fallback === 'auto' ? 'px' : fallback };
  if (len.unit === 'auto') return 'auto';
  const n = (len.n ?? 0) + delta;
  return serializeLength({ n, unit: len.unit });
}

const HEX = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const RGB = /^rgba?\(\s*[\d.%+\-/\s,]+\)$/i;
const HSL = /^hsla?\(\s*[\d.%+\-/\s,]+\)$/i;
const NAMED = /^(inherit|transparent|currentcolor|black|white)$/i;

export function parseColor(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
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

/** Parse a CSS margin/padding shorthand into four sides. */
export function parseShorthand(raw: string): Sides {
  const empty = emptySides();
  const s = raw.trim();
  if (!s || s === 'auto') return { top: s, right: s, bottom: s, left: s };
  const parts = s.split(/\s+/).filter(Boolean);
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
  const t = readProp(props, `${kind}-top`);
  const r = readProp(props, `${kind}-right`);
  const b = readProp(props, `${kind}-bottom`);
  const l = readProp(props, `${kind}-left`);
  if (t || r || b || l) return { top: t, right: r, bottom: b, left: l };
  const sh = readProp(props, kind);
  return sh ? parseShorthand(sh) : emptySides();
}

export function unitOf(raw: string, fallback: Unit = 'px'): Unit {
  const len = parseLength(raw);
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
  const parsed = parseLength(n + (UNIT_RE.test(n.trim()) ? '' : unit));
  if (parsed) return serializeLength(parsed);
  const fromPrev = parseLength(prev);
  const num = Number(n);
  if (Number.isFinite(num)) return serializeLength({ n: num, unit });
  if (fromPrev) return serializeLength({ n: fromPrev.n, unit });
  return '';
}

/** True when a CSS value is safe to put on a node (no url()/expression injection). */
export function isSafeCssValue(raw: string): boolean {
  const v = raw.trim();
  if (!v || v.length > 256) return false;
  if (/url\s*\(|expression\s*\(|javascript:|;|<\/|\/\*/i.test(v)) return false;
  return /^[a-zA-Z0-9#.,%+\-*/()!\s'"_]+$/.test(v);
}

export function isCssName(k: string): boolean {
  return /^[a-z]+(?:-[a-z]+)*$/.test(k);
}
