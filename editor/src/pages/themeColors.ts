/** The colours that crates/gesso-render/src/theme.rs works out from a theme, to show them in the editor. */
export type Rgb = number[];

/** Lowest contrast of text that WCAG 2.2 AA accepts. */
export const READABLE = 4.5;

export function parse(hex: string): Rgb | null {
  return /^#[\da-f]{6}$/i.test(hex) ? [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) : null;
}
export const toHex = (c: Rgb) => '#' + c.map((n) => n.toString(16).padStart(2, '0')).join('');

function luminance(c: Rgb): number {
  const [r, g, b] = c.map((n) => (n / 255 <= 0.04045 ? n / 255 / 12.92 : ((n / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function between(a: Rgb, b: Rgb): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
/** WCAG contrast of two `#rrggbb` colours, or null while one is still being typed. */
export function contrast(a: string, b: string): number | null {
  const [x, y] = [parse(a), parse(b)];
  return x && y && between(x, y);
}

/** A colour written in full, in short or as one of two words, as `read` in theme.rs. */
export function read(css: string): Rgb | null {
  const v = css.trim().toLowerCase();
  if (v === 'black') return [0, 0, 0];
  if (v === 'white') return [255, 255, 255];
  return parse(/^#[\da-f]{3}$/.test(v) ? '#' + [...v.slice(1)].map((c) => c + c).join('') : v);
}

/** `percent` of `top` over `under`. */
const mix = (top: Rgb, under: Rgb, percent: number) =>
  top.map((t, i) => Math.floor((t * percent + under[i] * (100 - percent) + 50) / 100));

export function readable(color: Rgb, ink: Rgb, on: Rgb[]): Rgb {
  for (let percent = 0; percent <= 100; percent += 4) {
    const c = mix(ink, color, percent);
    if (on.every((bg) => between(c, bg) >= READABLE)) return c;
  }
  return ink;
}

/** Every color of a theme by the name blocks use: `on-accent` is `var(--site-on-accent)`. */
export function palette(theme: { ink: string; paper: string; accent?: string }) {
  const ink = parse(theme.ink) ?? [24, 24, 27];
  const paper = parse(theme.paper) ?? [255, 255, 255];
  const accent = parse(theme.accent ?? '') ?? ink;
  const surface = mix(ink, paper, 5);
  const labels = [paper, ink, [255, 255, 255], [0, 0, 0]];
  const best = labels.reduce((a, b) => (between(b, accent) > between(a, accent) ? b : a));
  return {
    ink: toHex(ink),
    paper: toHex(paper),
    surface: toHex(surface),
    muted: toHex(readable(mix(ink, paper, 62), ink, [paper, surface])),
    line: toHex(mix(ink, paper, 16)),
    accent: toHex(accent),
    'on-accent': toHex(labels.find((c) => between(c, accent) >= READABLE) ?? best),
    link: toHex(readable(accent, ink, [paper, surface])),
  };
}
