import { expect, expectTypeOf, it, vi } from 'vitest';
import cases from '../../../crates/gesso-core/src/brush_cases.json';
import picture from '../../public/brush.svg?raw';
import brushSource from './brush.ts?raw';
import motionSource from './brushMotion.ts?raw';
import shapeSource from './brushShape.ts?raw';
import { draw, start, type Live } from './brush';
import { overhear } from './brushEvents';
import { FLICK, hurry, INTRO, LONGEST, motion, painted, step, typed, type Motion } from './brushMotion';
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
  draw(g as unknown as CanvasRenderingContext2D, m);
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

it('keeps every brush and its stroke inside the picture', () => {
  for (let code = -1; code < 4096; code++) {
    const s = shapeOf(code < 0 ? undefined : code);
    const { hairs, metal, handle } = brush(s, rest(s));
    for (const line of [...stroke(s), ...hairs, ...metal, ...handle]) for (const [x, y] of line) {
      if (Math.abs(x) > WIDTH / 2 - 8 || Math.abs(y) > HEIGHT / 2 - 8) expect.fail(`brush ${code} leaves the picture at ${x}, ${y}`);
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
  run(m, INTRO - m.now + 0.05);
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
  run(m, 0.15);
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
  expect(m.trail.length).toBeGreaterThan(3);
  expect(drawn(m).lines.length).toBeGreaterThan(pictured(still()).length);
  expect(settle(m)).toBeLessThan(2);
  expect([m.x, m.y]).toEqual([150, 60]);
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
  const strokes = () => m.trail.filter((mark) => mark.first).length;
  expect(strokes()).toBe(1);
  const marks = m.trail.length;
  m.pointer = null;
  run(m, 0.2);
  expect(m.trail.length).toBe(marks);
  m.pointer = at(-200, -100);
  run(m, 0.1);
  expect(strokes()).toBe(2);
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
    expect(m.angle).toBeGreaterThan(Math.PI / 2 + 0.3);
    const { hidden, dots } = drawn(m);
    const { points, alpha } = hidden[1];
    expect(alpha).toBe(1);
    const [x, y, r] = dots[0];
    for (let i = 0; i < 24; i++) expect(inside(x + r * Math.cos(i), y + r * Math.sin(i), points), `${code} at ${i}`).toBe(true);
    for (const [px, py] of points) expect(Math.max(Math.abs(px) - WIDTH / 2, Math.abs(py) - HEIGHT / 2)).toBeLessThan(0);
    m.secret = false;
    m.pointer = null;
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

it('listens to its own canvas and nothing in the form', () => {
  const heard: string[] = [];
  const frames: FrameRequestCallback[] = [];
  const target = (name: string) => ({
    addEventListener: (type: string) => heard.push(`${name} ${type}`), removeEventListener() {},
  });
  class Observer { observe() {} disconnect() {} }
  vi.stubGlobal('ResizeObserver', Observer);
  vi.stubGlobal('IntersectionObserver', Observer);
  vi.stubGlobal('document', { ...target('document'), hidden: false });
  vi.stubGlobal('devicePixelRatio', 2);
  vi.stubGlobal('requestAnimationFrame', (f: FrameRequestCallback) => frames.push(f));
  vi.stubGlobal('cancelAnimationFrame', () => {});
  const nothing = () => {};
  const g = {
    beginPath: nothing, moveTo: nothing, lineTo: nothing, quadraticCurveTo: nothing, arc: nothing, stroke: nothing, fill: nothing,
    setTransform: nothing, clearRect: nothing,
  };
  const canvas = {
    ...target('canvas'), width: 0, height: 0, style: {}, getContext: () => g,
    parentElement: { getBoundingClientRect: () => ({ width: 700, height: 900 }) },
  };
  try {
    const live = start(canvas as unknown as HTMLCanvasElement, { intro: false, secret: false });
    expect([canvas.width, canvas.height]).toEqual([1400, 1800]);
    expect(new Set(heard)).toEqual(new Set([
      'canvas pointermove', 'canvas pointerdown', 'canvas pointerup', 'canvas pointercancel', 'canvas pointerleave',
      'canvas mousedown', 'document visibilitychange',
    ]));
    // One frame to see that nothing moves, then none until something happens.
    frames.shift()!(16);
    expect(frames).toEqual([]);
    live.typed();
    live.typed();
    expect(frames.length).toBe(1);
    live.stop();
    expect(canvas.width).toBe(0);
  } finally {
    vi.unstubAllGlobals();
  }
});
