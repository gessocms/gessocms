/**
 * The brush on the sign-in page: a round brush in thin lines that has just laid
 * a stroke, and a dot under its tip, the first drop of paint. Every site has a
 * brush of its own, made from 12 bits of its name.
 */
export interface Shape {
  /** Half the width of the bristles where they are widest. */
  full: number;
  /** The length of the handle and half its width where it is widest. */
  long: number;
  thick: number;
  /** The angle of the brush above the ground, in radians. */
  lean: number;
  /** From a stroke that dips, -1, to one that arches, 1. */
  rise: number;
}

/** How the brush is held. */
export interface Pose {
  /** The tip. */
  x: number;
  y: number;
  angle: number;
  /** How far the hand is ahead of the tip, which bends the bristles. */
  aheadX: number;
  aheadY: number;
  /** How much of its length can be seen: less when it points away. */
  size: number;
  /** How far the bristles are pressed apart, from 0. */
  press: number;
}

export type Line = [x: number, y: number][];

/** The units of the drawing, which always fits the panel. Everything is placed from the middle; the tip rests in the dot. */
export const WIDTH = 666, HEIGHT = 430, DOT = [-68, 114, 29] as const;
export const LINE_WIDTH = 1.3, INK = '#141513', SIGNAL = '#ff4823', TURN = Math.PI * 2;
export const HAIRS = 31, STROKE = 22;
const BRISTLES = 150, METAL = 52, NECK = 29;

export const mix = (a: number, b: number, k: number) => a + (b - a) * k;
/** Always the same number from 0 to 1 for the same `i`. */
export const chance = (i: number) => {
  const v = Math.sin(i * 127.1 + 3.7) * 43758.5453;
  return v - Math.floor(v);
};

/** Twelve bits of a site's name. `gesso_core::brush::code` gives the same number. */
export function brushCode(name: string): number {
  let h = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(name)) h = Math.imul(h ^ byte, 0x01000193);
  return (h ^ (h >>> 12) ^ (h >>> 24)) & 0xfff;
}

/** Three bits each for the bristles, the handle, the lean and the stroke. Without a site it is the brush of Gesso itself. */
export function shapeOf(code = 0b011_011_101_011): Shape {
  const step = (at: number) => ((code >> at) & 7) / 7;
  const lean = mix(33, 54, step(6)) * Math.PI / 180;
  // As far as the edge of the picture, so that every handle fits at every angle.
  const reach = Math.min((WIDTH / 2 - 38 - DOT[0]) / Math.cos(lean), (HEIGHT / 2 - 14 + DOT[1]) / Math.sin(lean)) - BRISTLES - METAL - 10;
  return {
    full: mix(37, 53, step(0)), long: reach * mix(0.8, 1, step(3)), thick: mix(26, 21, step(3)), lean, rise: mix(-1, 1, step(9)),
  };
}

/** The middle of the stroke, `u` from 0 to 1, the dot. */
export function path({ rise }: Shape, u: number): [x: number, y: number] {
  const wave = 1 - rise * rise, v = 1 - u;
  const a = v * v * v, b = 3 * v * v * u, c = 3 * v * u * u, d = u * u * u;
  return [
    -275 * a - (263 - 66 * wave) * b - (140 - 18 * rise) * c + DOT[0] * d,
    (10 + 100 * rise + 30 * wave) * a + (15 - 100 * rise - 130 * wave) * b + (75 - 120 * rise + 115 * wave) * c + DOT[1] * d,
  ];
}

/** The lines of the stroke between two points of it: uneven where it began, with gaps where the paint ran out. */
export function stroke(s: Shape, upto = 1, after = 0): Line[] {
  const lines: Line[] = [];
  for (let i = 0; i < STROKE; i++) {
    const o = (i / (STROKE - 1)) * 2 - 1, dry = chance(i + 9);
    const at = (u: number): [x: number, y: number] => {
      const [x, y] = path(s, u), [x2, y2] = path(s, u + 0.01);
      const far = Math.hypot(x2 - x, y2 - y);
      const wide = (o + 0.09 * Math.sin(o * 5 + u * 8)) * (9 + 28 * Math.sin(Math.PI * (0.07 + 0.83 * u)));
      return [x - (y2 - y) / far * wide, y + (x2 - x) / far * wide];
    };
    let from = 0.19 * chance(i) ** 2 + 0.06 * o * o;
    // On the inside of a tight bend a line would curl up. It begins after that instead.
    for (let u = from; u < 0.3; u += 0.02) {
      const [x, y] = at(u), [x2, y2] = at(u + 0.02);
      if (Math.hypot(x2 - x, y2 - y) < 2) from = u + 0.02;
    }
    const gap = dry > 0.6 ? mix(0.2, 0.62, chance(i + 60)) : 9;
    // Under the brush the stroke is as round as its bristles.
    const front = upto < 1 ? upto - 0.07 * o * o : 1;
    let line: Line = [];
    for (let k = 0; k <= 32; k++) {
      const step = mix(from, 1, k / 32);
      if (step - 1 / 32 > front) break;
      if (step < after) continue;
      const u = Math.min(step, front);
      if (u > gap && u < gap + dry * 0.09) {
        if (line.length > 1) lines.push(line);
        line = [];
      } else if (u >= from) line.push(at(u));
    }
    if (line.length > 1) lines.push(line);
  }
  return lines;
}

/** Places a point of the brush: `along` from the tip, `across` from the middle. */
function hold(p: Pose) {
  const cos = Math.cos(p.angle), sin = -Math.sin(p.angle);
  const reach = BRISTLES * p.size * (1 - 0.16 * p.press);
  const handX = p.x + cos * reach + p.aheadX, handY = p.y + sin * reach + p.aheadY;
  const midX = handX - cos * reach * 0.6, midY = handY - sin * reach * 0.6;
  return (along: number, across: number): [number, number] => {
    if (along >= BRISTLES) {
      const l = (along - BRISTLES) * p.size;
      return [handX + cos * l - sin * across, handY + sin * l + cos * across];
    }
    // From the tip to the hand the bristles are a curve.
    const t = Math.max(0, along / BRISTLES), v = 1 - t;
    const dx = v * (midX - p.x) + t * (handX - midX), dy = v * (midY - p.y) + t * (handY - midY);
    const far = Math.hypot(dx, dy) || 1;
    return [
      v * v * p.x + 2 * v * t * midX + t * t * handX - (dy / far) * across,
      v * v * p.y + 2 * v * t * midY + t * t * handY + (dx / far) * across,
    ];
  };
}

/** Half the width of the bristles, `t` from 0, the tip, to 1, the metal. */
const hair = (s: Shape, p: Pose, t: number) =>
  (NECK * t ** 0.7 + (s.full - NECK) * Math.sin(Math.PI * t ** 0.85)) * (1 - (1 - t) ** 5) + p.press * 13 * Math.sin(Math.PI * Math.min(1, t + 0.25));
const band = (k: number) => mix(NECK + 2, 20, k);
/** The rim of a round thing seen from the side, nearer to the tip in the middle. Bristles, metal and handle meet along it. */
const rim = (side: number) => 5 * Math.sqrt(Math.max(0, 1 - side * side));
/** Half the width of the handle, `u` from 0, the metal, to 1, its end. */
const wood = (s: Shape, u: number) =>
  (mix(18, 6.5, u) + (s.thick - 12) * Math.sin(Math.PI * u ** 0.48) ** 2) * Math.sqrt(1 - Math.max(0, u * 26 - 25) ** 2);

/** How many times `i` can be halved: lines that count for less end sooner where it gets narrow. */
const rank = (i: number) => (i % 8 ? (i % 4 ? (i % 2 ? 0 : 1) : 2) : 3);

/** Every line of the brush: its bristles, then the metal band and the handle. */
export function brush(s: Shape, p: Pose): { hairs: Line[]; metal: Line[]; handle: Line[] } {
  const at = hold(p), hairs: Line[] = [], metal: Line[] = [], handle: Line[] = [];
  for (let i = 0; i < HAIRS; i++) {
    const o = (i / (HAIRS - 1)) * 2 - 1, side = Math.sin(o * 1.45) / Math.sin(1.45);
    const edge = i === 0 || i === HAIRS - 1;
    // Pressed down, the short ones reach the ground too.
    const end = edge ? 0 : ([0.3, 0.17, 0.07, 0][rank(i - 1)] + 0.1 * chance(i + 40)) * (1 - 0.9 * Math.min(1, Math.max(0, p.press) / 0.75));
    // A few bristles never lie with the others.
    const stray = i === 3 ? -9 : i === HAIRS - 3 ? 9 : i === 9 ? -4 : 0;
    const line: Line = [];
    for (let k = 0; k <= 9; k++) {
      const t = mix(1, end, k / 9);
      line.push(at(t * (BRISTLES + 5 - rim(side)), side * hair(s, p, t) + stray * (1 - t) ** 3));
    }
    hairs.push(line);
  }
  const hoop = (along: number, wide: number) => {
    const line: Line = [];
    for (let k = -4; k <= 4; k++) {
      const side = Math.sin(k * Math.PI / 8);
      line.push(at(along - rim(side), wide * side));
    }
    metal.push(line);
  };
  for (const l of [0, 3, 6, 17, 20, 23, 26, 40, 43, 46, 50]) hoop(BRISTLES + 5 + l, band(l / METAL));
  const top = BRISTLES + METAL + 5;
  for (const side of [-1, 1]) metal.push([at(BRISTLES + 5, side * band(0)), at(top, side * band(1))]);
  for (let i = 0; i <= 14; i++) {
    const side = Math.sin((i / 7 - 1) * Math.PI / 2);
    const end = i === 0 || i === 14 ? 1 : [0.6, 0.78, 0.985, 0.985][i === 7 ? 3 : rank(i)] - 0.05 * chance(i);
    const line: Line = [];
    for (let k = 0; k <= 16; k++) {
      const u = (1 - (1 - k / 16) ** 2.4) * end;
      line.push(at(top + s.long * u - rim(side) * (1 - u), side * wood(s, u)));
    }
    handle.push(line);
  }
  return { hairs, metal, handle };
}

/** The brush at rest, its tip in the dot. The hand is a little ahead, as at the end of a stroke. */
export const rest = (s: Shape): Pose => ({ x: DOT[0], y: DOT[1], angle: s.lean, aheadX: 10, aheadY: 12, size: 1, press: 0 });

type Pen = Pick<CanvasPath, 'moveTo' | 'quadraticCurveTo'>;

/** A smooth line through the middles between its points. */
export function trace(pen: Pen, line: Line): void {
  pen.moveTo(...line[0]);
  const last = line.length - 1;
  for (let i = 1; i <= last; i++) {
    const [x, y] = line[i], [x2, y2] = line[Math.min(last, i + 1)];
    pen.quadraticCurveTo(x, y, i + 1 < last ? (x + x2) / 2 : x2, i + 1 < last ? (y + y2) / 2 : y2);
    if (i + 1 >= last) break;
  }
}

/** The brush at rest, as a picture. */
export function still(code?: number): string {
  const s = shapeOf(code);
  const n = (v: number) => +v.toFixed(1);
  const draw = (lines: Line[]) => {
    let d = '';
    const pen: Pen = {
      moveTo: (x, y) => { d += `M${n(x)} ${n(y)}`; },
      quadraticCurveTo: (a, b, x, y) => { d += `Q${n(a)} ${n(b)} ${n(x)} ${n(y)}`; },
    };
    for (const line of lines) trace(pen, line);
    return `<path d="${d}"/>`;
  };
  const { hairs, metal, handle } = brush(s, rest(s));
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${-WIDTH / 2} ${-HEIGHT / 2} ${WIDTH} ${HEIGHT}" fill="none" stroke="${INK}" stroke-width="${LINE_WIDTH}">
${draw(stroke(s))}
<circle cx="${DOT[0]}" cy="${DOT[1]}" r="${DOT[2]}" fill="${SIGNAL}" stroke="none"/>
${draw(hairs)}
${draw([...metal, ...handle])}
</svg>
`;
}
