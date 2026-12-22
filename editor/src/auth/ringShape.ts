/**
 * The ring on the sign-in page: 112 thin lines, as the thin coats of gesso a
 * canvas gets, and a dot, the first stroke of paint. Every site has a ring of
 * its own, made from 12 bits of its name.
 */
export interface Shape {
  /** Half the length and half the width of the ring. */
  long: number;
  wide: number;
  /** Angles of the whole ring and of the lines along it, in radians. */
  tilt: number;
  twist: number;
  /** How much closer the lines are at one end of the ring than at the other. */
  pack: number;
}

/** The units of the drawing, which always fits the panel. The ring is in the middle, 3 units low; the dot is placed from there. */
export const WIDTH = 666, HEIGHT = 430, LOW = 3, DOT = [-6, -4, 29] as const;
export const LINES = 112, LINE_WIDTH = 1.3, INK = '#141513', SIGNAL = '#ff4823', TURN = Math.PI * 2;

const deg = Math.PI / 180;

/** Twelve bits of a site's name. `gesso_core::ring::code` gives the same number. */
export function ringCode(name: string): number {
  let h = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(name)) h = Math.imul(h ^ byte, 0x01000193);
  return (h ^ (h >>> 12) ^ (h >>> 24)) & 0xfff;
}

/** Three bits each for proportion, tilt, twist and spacing. Without a site it is the ring of Gesso itself. */
export function shapeOf(code?: number): Shape {
  if (code === undefined) return { long: 193, wide: 80, tilt: -19 * deg, twist: 52 * deg, pack: 0 };
  const step = (at: number, from: number, to: number) => from + ((to - from) * ((code >> at) & 7)) / 7;
  const wide = step(0, 72, 102);
  return { long: 245 - wide * 0.65, wide, tilt: step(3, -30, -4) * deg, twist: step(6, 32, 65) * deg, pack: step(9, -0.45, 0.45) };
}

/** One line, `at` an angle around the ring: its middle, both radii and its rotation. */
export function line(s: Shape, at: number): [x: number, y: number, rx: number, ry: number, turn: number] {
  const t = at + s.pack * Math.sin(at);
  const c = Math.cos(t), q = Math.sin(t), cos = Math.cos(s.tilt), sin = Math.sin(s.tilt);
  return [
    cos * s.long * c - sin * s.wide * q, sin * s.long * c + cos * s.wide * q,
    90 + 24 * c, 39 + 22 * q, s.twist + s.tilt + t / 2,
  ];
}

/** The ring at rest, as a picture. */
export function still(code?: number): string {
  const s = shapeOf(code);
  const n = (v: number) => +v.toFixed(2);
  let lines = '';
  for (let i = 0; i < LINES; i++) {
    const [x, y, rx, ry, turn] = line(s, (i / LINES) * TURN);
    lines += `<ellipse rx="${n(rx)}" ry="${n(ry)}" transform="translate(${n(x)} ${n(y)}) rotate(${n(turn / deg)})"/>\n`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${WIDTH} ${HEIGHT}" fill="none">
<g transform="translate(${WIDTH / 2} ${HEIGHT / 2 + LOW})"><g stroke="${INK}" stroke-width="${LINE_WIDTH}">
${lines}</g><circle cx="${DOT[0]}" cy="${DOT[1]}" r="${DOT[2]}" fill="${SIGNAL}"/></g>
</svg>
`;
}
