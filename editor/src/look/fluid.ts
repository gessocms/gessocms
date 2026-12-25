/** The window widths between which a size grows: those of the phone and the computer in the editor. */
const [NARROW, WIDE] = [390, 1280];

const short = (n: number) => String(Math.round(n * 1000) / 1000);

/** A size that is `from` pixels on a phone and `to` on a computer, and grows evenly between. */
export function fluid(from: number, to: number): string {
  const slope = (to - from) / (WIDE - NARROW);
  return `clamp(${short(Math.min(from, to))}px, ${short(from - slope * NARROW)}px + ${short(slope * 100)}vw, ${short(Math.max(from, to))}px)`;
}

/** What `fluid` was given, or null for any other value. */
export function readFluid(value: string): [from: number, to: number] | null {
  const [, low, , slope, high] = /^clamp\(([\d.]+)px, (-?[\d.]+)px \+ (-?[\d.]+)vw, ([\d.]+)px\)$/.exec(value) ?? [];
  if (!low || !high) return null;
  const sizes: [number, number] = [Number(low), Number(high)];
  return Number(slope) < 0 ? [sizes[1], sizes[0]] : sizes;
}
