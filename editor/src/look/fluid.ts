/** The window widths between which a size grows: those of the phone and the computer in the editor. */
const [NARROW, WIDE] = [390, 1280];
/** Pixels of 1rem in a browser whose reader did not ask for larger text. */
const REM = 16;

const short = (n: number, digits = 3) => String(Number(n.toFixed(digits)));
const rem = (px: number) => `${short(px / REM, 5)}rem`;

/** A size of text as people read it. It is stored in rem, so that it follows the text size a visitor chose in the browser. */
export const inPixels = (value: string) => value.replace(/(-?[\d.]+)rem\b/g, (_, n: string) => `${short(Number(n) * REM)}px`);

/** What is stored for a size that somebody typed. Anything but plain pixels stays as it is. */
export function sizeOf(typed: string): string {
  const px = /^(\d+(?:\.\d+)?)px$/.exec(typed)?.[1];
  return px ? rem(Number(px)) : typed;
}

/** A size that is `from` pixels on a phone and `to` on a computer, and grows evenly between. */
export function fluid(from: number, to: number): string {
  const slope = (to - from) / (WIDE - NARROW);
  const between = `${rem(from - slope * NARROW)} + ${short(slope * 100)}vw`;
  return `clamp(${[rem(Math.min(from, to)), between, rem(Math.max(from, to))].join(', ')})`;
}

/** What `fluid` was given, or null for any other value. Sites also have older ones, in pixels. */
export function readFluid(value: string): [from: number, to: number] | null {
  const [, low, , slope, high] = /^clamp\(([\d.]+)px, (-?[\d.]+)px \+ (-?[\d.]+)vw, ([\d.]+)px\)$/.exec(inPixels(value)) ?? [];
  if (!low || !high) return null;
  const sizes: [number, number] = [Number(low), Number(high)];
  return Number(slope) < 0 ? [sizes[1], sizes[0]] : sizes;
}
