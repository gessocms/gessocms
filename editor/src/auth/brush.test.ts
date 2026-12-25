import { afterEach, expect, expectTypeOf, it, vi } from 'vitest';
import cases from '../../../crates/gesso-core/src/brush_cases.json';
import picture from '../../public/brush.svg?raw';
import brushSource from './brush.ts?raw';
import motionSource from './brushMotion.ts?raw';
import shapeSource from './brushShape.ts?raw';
import { draw, inksFrom, start, type Live } from './brush';
import { overhear } from './brushEvents';
import { FLICK, hurry, INTRO, LONGEST, motion, painted, PAUSE, step, TRAIL, typed, type Motion } from './brushMotion';
import { brush, brushCode, DOT, HEIGHT, rest, shapeOf, still, stroke, trace, TURN, WIDTH, type Line } from './brushShape';

const INK = 'rgb(20,21,19)';

/** Runs the clock of a brush at 60 frames a second and gives the seconds until nothing moves. */
function settle(m: Motion, limit = 20): number {
  let time = 0;
  while (step(m, 1 / 60) && time < limit) time += 1 / 60;
  return time;
}
const run = (m: Motion, seconds: number) => {
  for (let i = 0; i < seconds * 60; i++) step(m, 1 / 60);
};
const at = (x: number, y: number) => ({ x, y, across: x / (WIDTH / 2), down: y / (HEIGHT / 2) });

/** What a frame draws, in the order it does: every line with its color, the dots, and what it hides behind the brush. */
function drawn(m: Motion) {
  const lines: { d: number[]; ink: string }[] = [], dots: number[][] = [], hidden: { alpha: number; points: Line }[] = [];
  let paths: number[][] = [], points: Line = [], letters = '';
  const g = {
    globalAlpha: 1, globalCompositeOperation: 'source-over', fillStyle: '', strokeStyle: '', lineWidth: 0, font: '',
    beginPath() { paths = []; points = []; },
    moveTo(...to: number[]) { paths.push(to); },
    quadraticCurveTo(...to: number[]) { paths[paths.length - 1].push(...to); },
    lineTo(x: number, y: number) { points.push([x, y]); },
    measureText: () => ({ width: 50 }),
    fillText(letter: string) { letters += letter; },
    arc: (...circle: number[]) => { dots.push(circle); },
    stroke() { for (const d of paths) lines.push({ d, ink: this.strokeStyle }); },
    fill() { if (this.globalCompositeOperation !== 'source-over') hidden.push({ alpha: this.globalAlpha, points }); },
    save() {}, restore() {}, rect() {}, clip() {},
  };
  draw(g as unknown as CanvasRenderingContext2D, m, inksFrom('rgb(20, 21, 19)'));
  return { lines, dots, hidden, letters, inks: lines.map((line) => line.ink) };
}
/** The lines of the still picture, as numbers. */
const pictured = (svg: string) => [...svg.matchAll(/<path d="(.*?)"/g)]
  .flatMap(([, d]) => d.split(/(?=M)/)).map((line) => line.split(/[MQ ]/).filter(Boolean).map(Number));

const inside = (x: number, y: number, shape: Line) => {
  let odd = false;
  shape.forEach(([ax, ay], i) => {
    const [bx, by] = shape[(i + 1) % shape.length];
    if (ay > y !== by > y && x < ((bx - ax) * (y - ay)) / (by - ay) + ax) odd = !odd;
  });
  return odd;
};

it('gives the same twelve bits as the server', () => {
  expect(cases.length).toBeGreaterThan(10);
  for (const { name, code } of cases) expect(brushCode(name), name).toBe(code);
});

it('keeps every brush and its stroke inside the picture, with some air at the sides', () => {
  for (let code = -1; code < 4096; code++) {
    const s = shapeOf(code < 0 ? undefined : code);
    const { hairs, metal, handle } = brush(s, rest(s));
    for (const line of [...stroke(s), ...hairs, ...metal, ...handle]) for (const [x, y] of line) {
      if (Math.abs(x) > WIDTH / 2 - 30 || Math.abs(y) > HEIGHT / 2 - 8) expect.fail(`brush ${code} leaves the picture at ${x}, ${y}`);
    }
  }
});

it('gives every brush its tip in the dot, bristles wider than the handle, and a handle longer than those', () => {
  for (let code = 0; code < 4096; code += 5) {
    const s = shapeOf(code), { hairs, handle } = brush(s, rest(s));
    const [tipX, tipY] = hairs[0][hairs[0].length - 1];
    expect(Math.hypot(tipX - DOT[0], tipY - DOT[1]), String(code)).toBeLessThan(2);
    expect(s.full, String(code)).toBeGreaterThan(s.thick + 6);
    const neck = handle[0][0], end = handle[0][handle[0].length - 1];
    expect(Math.hypot(end[0] - neck[0], end[1] - neck[1]), String(code)).toBeGreaterThan(140);
  }
});

it('never curls a line of the stroke', () => {
  for (let code = 0; code < 4096; code += 512) {
    for (const line of stroke(shapeOf(code))) for (let i = 2; i < line.length; i++) {
      const [[ax, ay], [bx, by], [cx, cy]] = line.slice(i - 2);
      const turn = Math.atan2((bx - ax) * (cy - by) - (by - ay) * (cx - bx), (bx - ax) * (cx - bx) + (by - ay) * (cy - by));
      expect(Math.abs(turn), `${code} at ${bx}, ${by}`).toBeLessThan(1);
    }
  }
});

it('leaves no gap between the bristles, the metal and the handle', () => {
  for (const code of [undefined, 0, 2153, 4095]) {
    const s = shapeOf(code), { hairs, metal, handle } = brush(s, rest(s));
    const away = (line: Line, [x, y]: Line[number]) => {
      let far = Infinity;
      for (let i = 1; i < line.length; i++) for (let k = 0; k <= 1; k += 0.1) {
        const [ax, ay] = line[i - 1], [bx, by] = line[i];
        far = Math.min(far, Math.hypot(ax + (bx - ax) * k - x, ay + (by - ay) * k - y));
      }
      return far;
    };
    // The hoops go along the metal, then come its two sides.
    for (const hair of hairs) expect(away(metal[0], hair[0])).toBeLessThan(3.5);
    for (const line of handle) expect(away(metal[metal.length - 3], line[0])).toBeLessThan(3.5);
    // The metal hides what is behind it, all of it.
    const { points } = drawn(motion(code, false)).hidden[0];
    for (const side of metal.slice(-2)) for (const end of side) expect(points.some(([x, y]) => Math.hypot(x - end[0], y - end[1]) < 0.01)).toBe(true);
  }
});

it('gives different names different brushes', () => {
  const shapes = new Set(Array.from({ length: 300 }, (_, i) => JSON.stringify(shapeOf(brushCode(`Studio ${i}`)))));
  expect(shapes.size).toBeGreaterThan(280);
});

it('keeps the picture for browsers without JavaScript up to date', () => {
  expect(picture).toBe(still());
});

it.each([undefined, 0, 2153, 4095])('draws at rest what the still picture shows: %s', (code) => {
  for (const intro of [false, true]) {
    const m = motion(code, intro);
    settle(m);
    const { lines, dots, inks } = drawn(m);
    const flat = pictured(still(code));
    expect(lines.length).toBe(flat.length);
    expect(lines.length).toBeGreaterThan(70);
    lines.forEach(({ d }, i) => {
      expect(d.length).toBe(flat[i].length);
      d.forEach((v, k) => expect(Math.abs(v - flat[i][k])).toBeLessThan(0.06));
    });
    expect(dots).toEqual([[...DOT, 0, TURN]]);
    expect(new Set(inks)).toEqual(new Set([INK]));
  }
});

it('draws a line from its first point to its last', () => {
  const told: number[][] = [];
  const pen = { moveTo: (...to: number[]) => { told.push(to); }, quadraticCurveTo: (...to: number[]) => { told.push(to); } };
  trace(pen, [[0, 0], [10, 0], [20, 0], [30, 6]]);
  expect(told).toEqual([[0, 0], [10, 0, 15, 0], [20, 0, 30, 6]]);
  told.length = 0;
  trace(pen, [[0, 0], [10, 4]]);
  expect(told).toEqual([[0, 0], [10, 4, 10, 4]]);
});

it('comes in, lays its stroke, then the dot, in less than two seconds', () => {
  const m = motion(undefined, true);
  // It starts beyond the edge of a panel twice as wide as the picture.
  for (const [x] of [...brush(m, m).hairs, ...brush(m, m).handle].flat()) expect(x).toBeLessThan(-WIDTH * 0.95);
  expect(drawn(m).lines).toEqual([]);
  let before = 0;
  while (painted(m) < 1) {
    step(m, 1 / 60);
    const now = stroke(m, painted(m)).flat().length;
    expect(now).toBeGreaterThanOrEqual(before);
    before = now;
  }
  expect(before).toBe(stroke(m).flat().length);
  expect(m.now).toBeLessThan(1.3);
  expect(drawn(m).dots[0][2]).toBeLessThan(20);
  expect(INTRO).toBeLessThan(2);
  // It lands a little too large and settles.
  let largest = 0;
  while (m.age < INTRO) {
    step(m, 1 / 60);
    largest = Math.max(largest, drawn(m).dots[0][2]);
  }
  expect(largest).toBeGreaterThan(DOT[2] * 1.05);
  step(m, 1 / 60);
  expect(drawn(m).dots[0][2]).toBeCloseTo(DOT[2]);
});

// Movement that starts by itself and goes on for longer needs a way to stop it.
it('stands still soon', () => {
  expect(settle(motion(undefined, true))).toBeLessThan(3);
  expect(step(motion(2153, false), 1 / 60)).toBe(false);
});

it('dabs once for a key, always the same, and keeps only so many', () => {
  const m = motion(undefined, false);
  typed(m);
  run(m, 0.05);
  expect(m.press).toBeGreaterThan(0.3);
  // The hand goes down a little, and the dot gives.
  const hand = rest(m);
  expect(Math.hypot(m.aheadX - hand.aheadX, m.aheadY - hand.aheadY)).toBeGreaterThan(4);
  expect(m.aheadY).toBeGreaterThan(hand.aheadY);
  expect(drawn(m).dots[0][2]).toBeGreaterThan(DOT[2] * 1.05);
  run(m, 0.15);
  expect(drawn(m).dots[0][2]).toBeCloseTo(DOT[2]);
  const { inks } = drawn(m);
  expect(inks.filter((ink) => ink !== INK).length).toBeGreaterThan(4);
  expect(inks.filter((ink) => ink === INK).length).toBeGreaterThan(60);
  for (let i = 0; i < 50; i++) typed(m);
  expect(m.flicks.length).toBe(20);
  expect(settle(m)).toBeLessThan(2);
  expect(m.flicks).toEqual([]);
  expect(m).toMatchObject(rest(m));
});

it('lets every key run through all the bristles, also when somebody types fast', () => {
  const m = motion(undefined, false);
  const keys: number[] = [];
  for (let key = 0; key < 30; key++) {
    keys.push(m.now);
    typed(m);
    run(m, 0.09);
    // Eleven keys a second. One that is dropped earlier would vanish in the middle of the brush.
    expect(m.flicks).toEqual(keys.filter((time) => m.now - time <= FLICK));
    expect(m.press).toBeLessThanOrEqual(1.3);
  }
});

it('follows the pointer, leaves a stroke that dries, and lets go of it', () => {
  const m = motion(undefined, false);
  m.pointer = at(150, 60);
  run(m, 0.15);
  // It has some weight: on its way, not there yet, with the hand ahead of the tip.
  expect(m.x).toBeGreaterThan(DOT[0] + 20);
  expect(m.x).toBeLessThan(148);
  expect(m.aheadX).toBeGreaterThan(rest(m).aheadX + 15);
  run(m, 0.3);
  m.pointer = at(20, -60);
  run(m, 0.3);
  expect(m.trail.length).toBeGreaterThan(3);
  expect(drawn(m).lines.length).toBeGreaterThan(pictured(still()).length);
  expect(settle(m)).toBeLessThan(2);
  expect([m.x, m.y]).toEqual([20, -60]);
  m.pointer = null;
  expect(settle(m)).toBeLessThan(2);
  expect(m).toMatchObject({ ...rest(shapeOf()), trail: [] });
  // The dot stays where it was painted.
  expect(drawn(m).dots).toEqual([[...DOT, 0, TURN]]);
});

it('begins a new stroke when the pointer comes back', () => {
  const m = motion(undefined, false);
  m.pointer = at(200, -100);
  run(m, 0.3);
  m.pointer = at(100, -100);
  run(m, 0.3);
  const strokes = () => m.trail.filter((mark) => !mark.way).length;
  const before = strokes();
  const marks = m.trail.length;
  m.pointer = null;
  run(m, 0.2);
  expect(m.trail.length).toBe(marks);
  m.pointer = at(-200, -100);
  run(m, 0.1);
  // Still on its way, and lifted.
  expect(m.trail.length).toBe(marks);
  run(m, 0.2);
  m.pointer = at(-100, -100);
  run(m, 0.1);
  expect(strokes()).toBe(before + 1);
});

it('lays nothing on its way to a pointer that has just come in', () => {
  const m = motion(undefined, false);
  for (let i = 0; i < 60; i++) {
    m.pointer = at(-250 + i, -40);
    step(m, 1 / 60);
    for (const mark of m.trail) expect(mark.x).toBeLessThan(-190);
  }
  expect(m.trail.length).toBeGreaterThan(3);
  // Somebody who never slows down paints too.
  const fast = motion(undefined, false);
  for (let i = 0; i < 24; i++) {
    fast.pointer = at(-300 + i * 25, -40);
    step(fast, 1 / 60);
  }
  expect(fast.trail.length).toBeGreaterThan(3);
});

it('begins a new stroke after a sharp turn, and never turns a line back on itself', () => {
  const m = motion(undefined, false);
  let strokes = 0, id = 0;
  for (let i = 0; i < 180; i++) {
    m.pointer = at(200 * Math.cos(i / 9), -100 + i / 2);
    step(m, 1 / 60);
    m.trail.forEach((mark, k) => {
      if (mark.id <= id) return;
      id = mark.id;
      if (!mark.way) strokes++;
      else expect(mark.nx * m.trail[k - 1].nx + mark.ny * m.trail[k - 1].ny).toBeGreaterThan(0);
    });
  }
  // One for each time the pointer turned back.
  expect(strokes).toBeGreaterThanOrEqual(6);
  expect(strokes).toBeLessThan(10);
});

it('lets the paint come out of the tip, and dries unevenly once it is lifted', () => {
  const m = motion(undefined, false);
  for (let i = 0; i < 90; i++) {
    m.pointer = at(-200 + 2 * i, -120);
    step(m, 1 / 60);
  }
  const rested = pictured(still()).length - brush(m, m).hairs.length - brush(m, m).metal.length - brush(m, m).handle.length;
  /** Where each line of the trail ends. */
  const ends = () => drawn(m).lines.slice(rested, -(pictured(still()).length - rested)).map(({ d }) => d.at(-2)!);
  const wet = Math.max(...ends()), tip = m.x;
  expect(tip - wet).toBeLessThan(3);
  // Every line comes close to it, so that no gap shows.
  expect(ends().filter((x) => x > tip - 16).length).toBe(TRAIL);
  m.pointer = null;
  run(m, PAUSE + 0.05);
  expect(Math.max(...ends())).toBeLessThan(wet - 1);
});

it('is never made of glass: the dot shines through only while the tip rests in it', () => {
  for (const [x, y] of [[-150, 150], [-190, 190], [-120, 200], [-240, 180]]) {
    const m = motion(undefined, false);
    m.pointer = at(x, y);
    settle(m);
    const { hidden } = drawn(m);
    expect(hidden.map(({ alpha }) => alpha)).toEqual([1, 1]);
    expect(hidden[1].points).toEqual(hidden[0].points);
  }
  expect(drawn(motion(undefined, false)).hidden.length).toBe(1);
});

it('paints narrow and full when slow, wide and dry when fast', () => {
  const sweep = (speed: number) => {
    const m = motion(undefined, false);
    for (let i = 0; i < 30; i++) {
      m.pointer = at(-200 + (speed * i) / 60, 0);
      step(m, 1 / 60);
    }
    return m.trail[m.trail.length - 1];
  };
  const slow = sweep(150), fast = sweep(2200);
  expect(fast.wide).toBeGreaterThan(slow.wide * 1.8);
  expect(slow.dry).toBe(0);
  expect(fast.dry).toBeGreaterThan(0.3);
});

it('never keeps more than so much of a trail, however long somebody plays', () => {
  const m = motion(undefined, false);
  for (let i = 0; i < 600; i++) {
    m.pointer = at(300 * Math.sin(i / 3), 200 * Math.cos(i / 4));
    step(m, 1 / 60);
    expect(m.trail.length).toBeLessThanOrEqual(LONGEST);
    for (const v of [m.x, m.y, m.aheadX, m.aheadY, m.press, m.angle]) expect(Math.abs(v)).toBeLessThan(500);
  }
});

it('paints in color while it is pressed down, and only then', () => {
  const m = motion(undefined, false);
  m.pointer = at(0, 0);
  run(m, 0.2);
  expect(new Set(drawn(m).inks)).toEqual(new Set([INK]));
  m.dragged = true;
  m.pointer = at(150, 0);
  run(m, 0.2);
  expect(new Set(drawn(m).inks)).toEqual(new Set([INK, 'rgb(255,72,35)']));
  expect(m.press).toBeGreaterThan(0.7);
  m.dragged = false;
  m.pointer = null;
  expect(settle(m)).toBeLessThan(2);
  expect(new Set(drawn(m).inks)).toEqual(new Set([INK]));
});

it('covers the dot for a secret, turns away from the form, and comes back', () => {
  for (let code = 0; code < 4096; code += 63) {
    const m = motion(code, false, true);
    m.pointer = at(150, 60);
    settle(m);
    expect(m).toMatchObject({ veil: 1, trail: [] });
    expect(m.angle).toBeGreaterThan(Math.PI / 2 + 0.2);
    const { hidden, dots } = drawn(m);
    const { points, alpha } = hidden[1];
    expect(alpha).toBe(1);
    const [x, y, r] = dots[0];
    for (let i = 0; i < 24; i++) expect(inside(x + r * Math.cos(i), y + r * Math.sin(i), points), `${code} at ${i}`).toBe(true);
    for (const [px, py] of points) expect(Math.max(Math.abs(px) - WIDTH / 2, Math.abs(py) - HEIGHT / 2)).toBeLessThan(-8);
    // Pressed down, every bristle reaches the ground, or there would be a hole in the middle.
    const { hairs } = brush(m, m);
    for (const hair of hairs) expect(Math.hypot(hair.at(-1)![0] - m.x, hair.at(-1)![1] - m.y), String(code)).toBeLessThan(18);
    m.secret = false;
    m.pointer = null;
    // It turns back before the dot can be seen through it.
    run(m, 0.1);
    expect(drawn(m).hidden[1].alpha).toBe(1);
    settle(m);
    expect(m).toMatchObject({ veil: 0, ...rest(shapeOf(code)) });
    expect(drawn(m).hidden.length).toBe(1);
  }
});

it('covers the dot soon also when a secret has the focus during the arrival', () => {
  const m = motion(undefined, true, true);
  run(m, 1.2);
  expect(m.veil).toBeGreaterThan(0.9);
});

it('shakes and changes color for a moment after a refusal', () => {
  const m = motion(undefined, false);
  const before = drawn(m).lines.at(-1)!.d[0];
  m.refused = m.now;
  run(m, 0.03);
  const { lines, inks } = drawn(m);
  expect(inks).not.toContain(INK);
  expect(Math.abs(lines.at(-1)!.d[0] - before)).toBeGreaterThan(5);
  run(m, 1);
  expect(new Set(drawn(m).inks)).toEqual(new Set([INK]));
  expect(step(m, 1 / 60)).toBe(false);
});

it('changes its shape on the way, not at once', () => {
  const m = motion(0, false);
  m.goal = shapeOf(4095);
  run(m, 0.1);
  expect(m.full).toBeGreaterThan(shapeOf(0).full);
  expect(m.full).toBeLessThan(shapeOf(4095).full);
  settle(m);
  expect(m).toMatchObject({ ...shapeOf(4095), ...rest(shapeOf(4095)) });
});

it('ends in under half a second, and sooner once the workspace is there', () => {
  const end = (m: Motion, fps: number, ready = Infinity) => {
    m.done = 0;
    let time = 0;
    while (m.done < 1) {
      if (time >= ready) hurry(m);
      step(m, 1 / fps);
      time += 1 / fps;
    }
    return time;
  };
  for (const fps of [120, 60, 12]) expect(end(motion(undefined, false), fps)).toBeLessThan(0.44 + 1.1 / fps);
  expect(end(motion(undefined, false), 120, 0.1)).toBeLessThan(0.28);
  // Also from the middle of the arrival, and while it covers the dot.
  for (const m of [motion(undefined, false), motion(undefined, true), motion(4095, false, true)]) {
    end(m, 60);
    const { lines, dots, letters } = drawn(m);
    expect(lines).toEqual([]);
    expect(letters).toBe('gesso');
    expect(dots.length).toBe(1);
    expect(dots[0][2]).toBeCloseTo(0.145 * 92);
  }
});

it('sweeps within the height of the letters, and the dot follows the brush', () => {
  const m = motion(undefined, false);
  m.done = 0;
  // The letters are 50 wide here, less 8 between them.
  const left = -(5 * (50 - 0.085 * 92) + 0.4 * 92) / 2;
  let swept = 0;
  while (step(m, 1 / 120) && m.done < 1) {
    const { lines, dots, hidden } = drawn(m);
    for (const { d } of lines.filter(({ d }) => d.filter((_, i) => i % 2).every((y) => y === d[1]))) {
      swept++;
      expect(d[0]).toBeGreaterThanOrEqual(left);
      expect(d[1]).toBeGreaterThanOrEqual(28 - 60);
      expect(d[1]).toBeLessThanOrEqual(28 + 20);
    }
    const [x, y, r] = dots[0];
    if (m.done > 0.3) for (let i = 0; i < 24; i++) expect(inside(x + r * Math.cos(i), y + r * Math.sin(i), hidden[0].points), `at ${m.done}`).toBe(false);
  }
  expect(swept).toBeGreaterThan(50);
});

it('starts moving again when something happens', () => {
  const m = motion(undefined, false);
  expect(step(m, 1 / 60)).toBe(false);
  typed(m);
  expect(step(m, 1 / 60)).toBe(true);
});

// The rule for this decoration: it hears that something happened, never what was typed.
it('has no way to receive or look up what is in the form', () => {
  expectTypeOf<Parameters<Live['typed']>>().toEqualTypeOf<[]>();
  expectTypeOf<Parameters<Live['refused']>>().toEqualTypeOf<[]>();
  expectTypeOf<Parameters<Live['secret']>>().toEqualTypeOf<[on: boolean]>();
  expectTypeOf<Parameters<Live['shape']>>().toEqualTypeOf<[code?: number]>();
  expectTypeOf<Parameters<Live['done']>>().toEqualTypeOf<[open: () => boolean, end: () => void]>();
  expectTypeOf<Parameters<typeof start>[1]>().toEqualTypeOf<{ code?: number; intro: boolean; secret: boolean }>();

  const reach = /\bvalue\b|querySelector|getElement|activeElement|\bforms\b|FormData|\bclosest\b|children|Sibling|\bkey(down|up|press)?\b|['"](input|change|keydown|paste)['"]|fetch|XMLHttp|sendBeacon|WebSocket|[sS]torage|cookie|\blocation\b|postMessage/;
  for (const [name, source] of Object.entries({ brushSource, motionSource, shapeSource })) {
    // Comments may say what the code does not do.
    const code = source.replace(/\/\*[\s\S]*?\*\/|\/\/.*/g, '');
    expect(code.match(reach)?.[0], name).toBeUndefined();
  }
});

it('hears from the form that something happened, and nobody reads the field for it', () => {
  const field = (tag: string, autocomplete?: string) => ({
    matches: (selectors: string) => selectors.split(', ').some((s) => s === tag || s === `[autocomplete=${autocomplete}]`),
    get value(): string { throw new Error('the field was read'); },
  });
  const told: unknown[][] = [];
  const brush = new Proxy({} as Live, { get: (_, name) => (...args: unknown[]) => told.push([name, ...args]) });
  const hear = (type: string, target: object, busy = false) => {
    told.length = 0;
    const event = { type, target, get data(): string { throw new Error('the letter was read'); } };
    overhear(event as unknown as Event, brush, (on) => told.push(['secret', on]), busy);
    return [...told];
  };
  for (const plain of [field('input', 'name'), field('input', 'username')]) {
    expect(hear('input', plain)).toEqual([['typed']]);
    expect(hear('focusin', plain)).toEqual([['secret', false]]);
  }
  // Passwords, codes, the setup token and recovery keys, also those that a later form adds.
  for (const secret of [field('input', 'current-password'), field('input', 'one-time-code'), field('input', 'off'), field('textarea')]) {
    expect(hear('input', secret)).toEqual([]);
    expect(hear('focusin', secret)).toEqual([['secret', true]]);
    expect(hear('focusout', secret)).toEqual([['secret', false]]);
    expect(hear('focusout', secret, true)).toEqual([['secret', true]]);
  }
  expect(hear('focusin', field('button'))).toEqual([['secret', false]]);
});

/** A browser for `start` with everything it touches, where frames come when the test says so. */
function stage(wide = 700, high = 900, hidden = false) {
  const heard: string[] = [], signals = new Set<AbortSignal>(), frames = new Map<number, FrameRequestCallback>();
  const on: Record<string, (e: object) => void> = {};
  const target = (name: string) => ({
    addEventListener: (type: string, hear: (e: object) => void, { signal }: { signal: AbortSignal }) => {
      heard.push(`${name} ${type}`);
      signals.add(signal);
      on[type] = hear;
    },
    removeEventListener() {},
  });
  const observers: { tell: (entries: object[]) => void; live: boolean }[] = [];
  class Observer {
    live = false;
    constructor(public tell: (entries: object[]) => void) { observers.push(this); }
    observe() { this.live = true; }
    disconnect() { this.live = false; }
  }
  const page = { ...target('document'), hidden };
  vi.stubGlobal('ResizeObserver', class extends Observer {});
  vi.stubGlobal('IntersectionObserver', class extends Observer {});
  vi.stubGlobal('document', page);
  vi.stubGlobal('devicePixelRatio', 2);
  const ink = { color: 'rgb(20, 21, 19)' };
  vi.stubGlobal('getComputedStyle', () => ink);
  let id = 0, time = 0;
  vi.stubGlobal('requestAnimationFrame', (f: FrameRequestCallback) => { frames.set(++id, f); return id; });
  vi.stubGlobal('cancelAnimationFrame', (it: number) => frames.delete(it));
  // What the last frame drew.
  let picture: unknown[] = [];
  const g = new Proxy({} as Record<string, unknown>, {
    get: (_, name) => (...told: unknown[]) => {
      if (name === 'clearRect') picture = [];
      if (name === 'moveTo' || name === 'arc') picture.push(...told);
      return { width: 50 };
    },
    set: (_, name, value) => { if (name === 'strokeStyle') picture.push(value); return true; },
  });
  const captured: number[] = [];
  const canvas = {
    ...target('canvas'), width: 0, height: 0, style: {}, getContext: () => g, setPointerCapture: (it: number) => captured.push(it),
    getBoundingClientRect: () => ({ left: 0, top: 0 }),
    parentElement: { getBoundingClientRect: () => ({ width: wide, height: high }) },
  };
  /** Shows frames until there are none, or for so many seconds. Returns how long it took. */
  const play = (seconds = 20) => {
    const from = time;
    while (frames.size && time - from < seconds * 1000) {
      const now = [...frames.values()];
      frames.clear();
      time += 1000 / 60;
      for (const frame of now) frame(time);
    }
    return (time - from) / 1000;
  };
  const point = (type: string, x: number, y: number, more = {}) =>
    on[type]({ isPrimary: true, button: 0, pointerId: 7, clientX: x, clientY: y, ...more });
  return {
    heard, signals, frames, on, observers, page, canvas, captured, play, point, picture: () => JSON.stringify(picture),
    see: (isIntersecting: boolean) => observers[1].tell([{ isIntersecting: !isIntersecting }, { isIntersecting }]),
    ink,
    hide: (off: boolean) => { page.hidden = off; on.visibilitychange({}); },
    begin: (intro = false) => start(canvas as unknown as HTMLCanvasElement, { intro, secret: false }),
  };
}
afterEach(() => { vi.unstubAllGlobals(); });

it('listens to its own canvas and nothing in the form, and leaves the focus there', () => {
  const { heard, on, canvas, frames, play, begin } = stage();
  const live = begin();
  expect([canvas.width, canvas.height]).toEqual([1400, 1800]);
  expect(new Set(heard)).toEqual(new Set([
    'canvas pointermove', 'canvas pointerdown', 'canvas pointerup', 'canvas pointercancel', 'canvas pointerleave',
    'canvas mousedown', 'document visibilitychange',
  ]));
  // One frame to see that nothing moves, then none until something happens.
  expect(play()).toBeCloseTo(1 / 60);
  live.typed();
  live.typed();
  expect(frames.size).toBe(1);
  const prevented = vi.fn();
  on.mousedown({ preventDefault: prevented });
  expect(prevented).toHaveBeenCalledOnce();
});

it('takes its ink from the page, and never changes the color of the dot', () => {
  const { play, picture, ink, point, begin } = stage();
  ink.color = 'rgb(241, 242, 238)';
  begin();
  play();
  expect(picture()).toContain('rgb(241,242,238)');
  expect(picture()).not.toContain('rgb(20,21,19)');
  point('pointerdown', 200, 300);
  play(0.4);
  expect(picture()).toContain('rgb(255,72,35)');
});

it('draws nothing in a hidden tab or out of view, and goes on afterwards', () => {
  const { frames, play, see, hide, begin } = stage();
  const live = begin(true);
  play(0.5);
  for (const away of [hide, (off: boolean) => see(!off)]) {
    expect(frames.size).toBe(1);
    away(true);
    expect(frames.size).toBe(0);
    live.typed();
    live.refused();
    expect(frames.size).toBe(0);
    away(false);
    expect(frames.size).toBe(1);
    play(0.1);
  }
  // In view, but in a hidden tab.
  hide(true);
  see(false);
  see(true);
  expect(frames.size).toBe(0);
});

it('leaves nothing behind when it is stopped', () => {
  const { frames, signals, observers, canvas, play, begin } = stage();
  const live = begin(true), end = vi.fn();
  expect(observers.map(({ live }) => live)).toEqual([true, true]);
  play(0.2);
  live.done(() => false, end);
  expect(frames.size).toBe(1);
  live.stop();
  expect(end).toHaveBeenCalledOnce();
  expect(frames.size).toBe(0);
  expect(observers.map(({ live }) => live)).toEqual([false, false]);
  expect([...signals].map(({ aborted }) => aborted)).toEqual([true]);
  expect(canvas.width).toBe(0);
  live.typed();
  expect(frames.size).toBe(0);
});

it('says when the last animation is over: once, sooner when the workspace is open, and at once when nobody sees it', () => {
  const last = (open: () => boolean, prepare?: (it: ReturnType<typeof stage>) => void) => {
    const it = stage(), end = vi.fn(), live = it.begin();
    it.play();
    prepare?.(it);
    live.done(open, end);
    const time = it.play(2);
    expect(end).toHaveBeenCalledOnce();
    return time;
  };
  const whole = last(() => false);
  expect(whole).toBeGreaterThan(0.4);
  expect(whole).toBeLessThan(0.5);
  expect(last(() => true)).toBeLessThan(0.2);
  expect(last(() => false, ({ hide }) => hide(true))).toBe(0);
  expect(last(() => false, ({ see }) => see(false))).toBe(0);
});

it('never draws more than eight million pixels', () => {
  const { canvas, begin } = stage(3000, 2000);
  begin();
  expect(canvas.width * canvas.height).toBeLessThanOrEqual(8e6);
  expect(canvas.width * canvas.height).toBeGreaterThan(7.9e6);
  expect(canvas.width / canvas.height).toBeCloseTo(1.5);
});

it('follows one finger or the main button, holds on to it while it is down, and goes back', () => {
  const { frames, captured, play, point, picture, begin } = stage();
  begin();
  play();
  const still = picture();
  point('pointermove', 100, 100, { isPrimary: false });
  point('pointerdown', 100, 100, { isPrimary: false });
  point('pointerdown', 100, 100, { button: 2 });
  expect(frames.size).toBe(0);
  expect(captured).toEqual([]);

  point('pointerdown', 200, 300);
  expect(captured).toEqual([7]);
  play(0.4);
  point('pointermove', 400, 300);
  play(0.2);
  expect(picture()).toContain('rgb(255,72,35)');
  // Beyond the edge it is still held.
  point('pointerleave', -50, 300);
  play();
  expect(picture()).not.toBe(still);
  point('pointerup', -50, 300);
  point('pointerleave', -50, 300);
  play();
  expect(picture()).toBe(still);

  point('pointermove', 400, 300);
  play();
  expect(picture()).not.toBe(still);
  point('pointercancel', 400, 300);
  play();
  expect(picture()).toBe(still);
});
