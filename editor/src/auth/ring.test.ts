import { expect, expectTypeOf, it, vi } from 'vitest';
import cases from '../../../crates/gesso-core/src/ring_cases.json';
import orbit from '../../public/orbit.svg?raw';
import ringSource from './ring.ts?raw';
import motionSource from './ringMotion.ts?raw';
import shapeSource from './ringShape.ts?raw';
import { draw, start, type Live } from './ring';
import { overhear } from './ringEvents';
import { drag, hurry, INTRO, motion, step, stir, typed, type Motion } from './ringMotion';
import { HEIGHT, line, LINES, LOW, ringCode, shapeOf, still, TURN, WIDTH } from './ringShape';

/** Runs the clock of a ring at 60 frames a second and gives the seconds until nothing moves. */
function settle(m: Motion, limit = 20): number {
  let time = 0;
  while (step(m, 1 / 60) && time < limit) time += 1 / 60;
  return time;
}
const run = (m: Motion, seconds: number) => {
  for (let i = 0; i < seconds * 60; i++) step(m, 1 / 60);
};

/** What a frame draws, in the order it does. */
function drawn(m: Motion) {
  const lines: number[][] = [], dots: number[][] = [], inks: string[] = [];
  let ellipse = false;
  const g = {
    globalAlpha: 1, fillStyle: '', strokeStyle: '', lineWidth: 0, font: '',
    beginPath() {}, closePath() {}, fillText() {},
    measureText: () => ({ width: 50 }),
    ellipse: (...at: number[]) => { ellipse = true; lines.push(at); },
    arc: (...at: number[]) => { ellipse = false; dots.push(at); },
    stroke() { if (ellipse) inks.push(this.strokeStyle); },
    fill() {},
  };
  draw(g as unknown as CanvasRenderingContext2D, m);
  return { lines, dots, inks };
}
/** The numbers of the still picture, line by line. */
const pictured = (svg: string) => [...svg.matchAll(/<ellipse rx="(.*?)" ry="(.*?)" transform="translate\((.*?) (.*?)\) rotate\((.*?)\)"/g)]
  .map(([, rx, ry, x, y, turn]) => [x, y, rx, ry, turn].map(Number));

it('gives the same twelve bits as the server', () => {
  expect(cases.length).toBeGreaterThan(10);
  for (const { name, code } of cases) expect(ringCode(name), name).toBe(code);
});

it('keeps every ring inside the picture, and open enough for the dot', () => {
  for (let code = -1; code < 4096; code++) {
    const s = shapeOf(code < 0 ? undefined : code);
    let left = 0, right = 0, top = 0, bottom = 0;
    for (let i = 0; i < LINES; i += 2) {
      const [x, y, rx, ry, turn] = line(s, (i / LINES) * TURN);
      const across = Math.hypot(rx * Math.cos(turn), ry * Math.sin(turn));
      const down = Math.hypot(rx * Math.sin(turn), ry * Math.cos(turn));
      left = Math.min(left, x - across);
      right = Math.max(right, x + across);
      top = Math.min(top, y - down);
      bottom = Math.max(bottom, y + down);
    }
    if (-left > WIDTH / 2 - 12 || right > WIDTH / 2 - 12 || -top > HEIGHT / 2 - 8 || bottom + LOW > HEIGHT / 2 - 8) {
      expect.fail(`ring ${code} leaves the picture: ${[left, right, top, bottom]}`);
    }
  }
});

it('gives different names different rings', () => {
  const shapes = new Set(Array.from({ length: 300 }, (_, i) => JSON.stringify(shapeOf(ringCode(`Studio ${i}`)))));
  expect(shapes.size).toBeGreaterThan(280);
});

it('keeps the picture for browsers without JavaScript up to date', () => {
  expect(orbit).toBe(still());
});

it.each([undefined, 0, 2153, 4095])('draws at rest what the still picture shows: %s', (code) => {
  for (const intro of [false, true]) {
    const m = motion(code, intro);
    settle(m);
    const { lines, dots, inks } = drawn(m);
    const picture = pictured(still(code));
    expect(lines.length).toBe(LINES);
    expect(picture.length).toBe(LINES);
    picture.forEach(([x, y, rx, ry, turn], i) => {
      const [a, b, c, d, angle] = lines[i];
      for (const [live, flat] of [[a, x], [b, y], [c, rx], [d, ry], [(angle * 180) / Math.PI, turn]]) {
        expect(Math.abs(live - flat)).toBeLessThan(0.006);
      }
    });
    expect(dots).toEqual([[-6, -4, 29, 0, TURN]]);
    expect(new Set(inks)).toEqual(new Set(['rgb(20,21,19)']));
  }
});

it('lays the lines one by one, then the dot, in less than two seconds', () => {
  const m = motion(undefined, true);
  expect(drawn(m).lines).toEqual([]);
  let before = 0;
  while (m.now < 1) {
    step(m, 1 / 60);
    const now = drawn(m).lines.length;
    expect(now).toBeGreaterThanOrEqual(before);
    before = now;
  }
  expect(before).toBeGreaterThan(90);
  expect(drawn(m).dots[0][2]).toBeLessThan(1);
  expect(INTRO).toBeLessThan(2);
  run(m, INTRO - 1);
  expect(drawn(m).dots[0][2]).toBeCloseTo(29);
});

// Movement that starts by itself and goes on for longer needs a way to stop it.
it('stands still within five seconds', () => {
  expect(settle(motion(undefined, true))).toBeLessThan(5);
  expect(step(motion(2153, false), 1 / 60)).toBe(false);
});

it('sends one pulse for a key, and keeps only so many', () => {
  const m = motion(undefined, false);
  typed(m);
  run(m, 0.4);
  const { inks } = drawn(m);
  expect(inks.filter((ink) => ink !== 'rgb(20,21,19)').length).toBeGreaterThan(5);
  expect(inks.filter((ink) => ink === 'rgb(20,21,19)').length).toBeGreaterThan(60);
  for (let i = 0; i < 50; i++) typed(m);
  expect(m.waves.length).toBe(20);
  settle(m);
  expect(m.waves).toEqual([]);
});

it('lets every pulse fade out, also when somebody types fast', () => {
  const m = motion(undefined, false);
  for (let key = 0; key < 30; key++) {
    const oldest = m.waves[0];
    typed(m);
    // Eleven keys a second. A pulse that is dropped earlier would vanish in the middle of the ring.
    expect(m.waves[0]).toBe(oldest ?? m.now);
    run(m, 0.09);
  }
});

it('follows the pointer, and lets go of it', () => {
  const m = motion(undefined, false);
  m.pointer = { x: 150, y: 60, across: 0.5, down: 0.3 };
  settle(m);
  expect([m.x, m.y]).toEqual([-6 + 156 * 0.8, -4 + 64 * 0.8]);
  expect(m.near).toBe(1);
  m.pointer = null;
  settle(m);
  expect(m).toMatchObject({ x: -6, y: -4, near: 0, across: 0, down: 0 });
});

it('keeps turning after a drag, never too fast, and finds its shape again', () => {
  const m = motion(undefined, false);
  m.dragged = true;
  for (let i = 0; i < 10; i++) { drag(m, 200, 1 / 120); step(m, 1 / 120); }
  expect(m.speed).toBe(14);
  const spin = m.spin;
  m.dragged = false;
  run(m, 0.2);
  expect(m.spin).toBeGreaterThan(spin + 1);
  expect(settle(m)).toBeLessThan(10);
  expect(m).toMatchObject({ spin: 0, speed: 0, flow: 0 });
});

it('closes over the dot for a secret, and opens again', () => {
  const m = motion(undefined, false, true);
  m.pointer = { x: 150, y: 60, across: 0.5, down: 0.3 };
  settle(m);
  expect(m).toMatchObject({ veil: 1, near: 0, x: -6, y: -4 });
  m.secret = false;
  m.pointer = null;
  settle(m);
  expect(m.veil).toBe(0);
});

it('shakes and changes color for a moment after a refusal', () => {
  const m = motion(undefined, false);
  m.refused = m.now;
  run(m, 0.03);
  const { lines, inks } = drawn(m);
  expect(inks).not.toContain('rgb(20,21,19)');
  expect(Math.abs(lines[0][0] - line(shapeOf(), 0)[0])).toBeGreaterThan(5);
  run(m, 1);
  expect(new Set(drawn(m).inks)).toEqual(new Set(['rgb(20,21,19)']));
});

it('changes its shape on the way, not at once', () => {
  const m = motion(undefined, false);
  m.goal = shapeOf(4095);
  run(m, 0.1);
  expect(m.wide).toBeGreaterThan(80);
  expect(m.wide).toBeLessThan(102);
  settle(m);
  expect(m).toMatchObject(shapeOf(4095));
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
  const m = motion(undefined, false);
  end(m, 60);
  const { lines, dots } = drawn(m);
  expect(lines).toEqual([]);
  expect(dots.length).toBe(1);
  expect(dots[0][2]).toBeCloseTo(0.145 * 92);
});

it('starts moving again when something happens', () => {
  const m = motion(undefined, false);
  expect(step(m, 1 / 60)).toBe(false);
  stir(m);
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
  for (const [name, source] of Object.entries({ ringSource, motionSource, shapeSource })) {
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
  const ring = new Proxy({} as Live, { get: (_, name) => (...args: unknown[]) => told.push([name, ...args]) });
  const hear = (type: string, target: object, busy = false) => {
    told.length = 0;
    const event = { type, target, get data(): string { throw new Error('the letter was read'); } };
    overhear(event as unknown as Event, ring, (on) => told.push(['secret', on]), busy);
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
  const g = { beginPath: nothing, closePath: nothing, ellipse: nothing, arc: nothing, stroke: nothing, fill: nothing, setTransform: nothing, clearRect: nothing };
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
