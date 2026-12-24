import { chance, DOT, mix, path, rest, shapeOf, type Pose, type Shape } from './brushShape';

/** Seconds until the brush touches down, has laid its stroke, and rests in the dot. */
export const LANDED = 0.3, PAINTED = 1.25, INTRO = 1.7;
/** Seconds of the last animation, and of what is left of it once the workspace is there. */
const DONE = 0.44, HURRY = 0.16;
/** Seconds for a key to run through the bristles. */
export const FLICK = 0.5;
/** Points of a trail, and lines in it. What is older dries first. */
export const LONGEST = 80, TRAIL = 16;
/** Seconds until a line of the trail is dry. */
export const dries = (i: number) => 0.5 + 0.9 * chance(i + 21);

/** A place where the brush was: its middle, the line across it and half its width there. */
export interface Mark {
  x: number;
  y: number;
  nx: number;
  ny: number;
  wide: number;
  /** How much of the line is missing, from 0 to 1. */
  dry: number;
  /** How far the tip went in this stroke until here: 0 where it begins. */
  way: number;
  /** Laid while the brush was pressed down, in color. */
  color: boolean;
  at: number;
  id: number;
}

/** Seconds after which a brush that stood still, or was lifted, begins a new stroke. */
export const PAUSE = 0.25;

export interface Motion extends Shape, Pose {
  now: number;
  /** Seconds into the arrival, up to `INTRO`. */
  age: number;
  /** The shape it has, or is on its way to. */
  goal: Shape;
  /** Speeds of the tip, the hand and the pressure. */
  dx: number;
  dy: number;
  handX: number;
  handY: number;
  push: number;
  /** Where the pointer is, in the units of the drawing, and in the panel from -1 to 1. */
  pointer: { x: number; y: number; across: number; down: number } | null;
  dragged: boolean;
  trail: Mark[];
  /** When the pointer came in, and whether the tip has reached it and paints. */
  came: number;
  down: boolean;
  /** How far the brush has turned away to cover the dot. */
  veil: number;
  secret: boolean;
  /** When a key was pressed, while it runs through the bristles. */
  flicks: number[];
  refused: number;
  /** From 0 to 1 while the brush uncovers the wordmark; -1 before. */
  done: number;
  pace: number;
}

export const clamp = (v: number, from = 0, to = 1) => Math.max(from, Math.min(to, v));
const smooth = (v: number) => v * v * (3 - 2 * v);

export function motion(code: number | undefined, intro: boolean, secret = false): Motion {
  const goal = shapeOf(code);
  const m: Motion = {
    ...goal, ...rest(goal), goal, now: 0, age: intro ? 0 : INTRO, dx: 0, dy: 0, handX: 0, handY: 0, push: 0, pointer: null, dragged: false,
    trail: [], came: 0, down: false, veil: 0, secret, flicks: [], refused: -9, done: -1, pace: 1 / DONE,
  };
  if (intro) [m.x, m.y] = arrival(m);
  return m;
}

/** How much of the stroke is there. */
export const painted = (m: Motion) => smooth(clamp((m.age - LANDED) / (PAINTED - LANDED)));

/** Where the tip is on its way in: from beyond the left edge to the start of the stroke, and along it. */
function arrival(m: Motion): [number, number] {
  const [x, y] = path(m, painted(m));
  const far = (1 - clamp(m.age / LANDED)) ** 2;
  return [x - 720 * far, y - 70 * far];
}

export function typed(m: Motion): void {
  // Always the same dab, whatever the key.
  m.push = 25;
  // The hand goes a little way towards the tip.
  m.handX = -230 * Math.cos(m.angle);
  m.handY = 230 * Math.sin(m.angle);
  m.flicks.push(m.now);
  // More than anybody types in that time, so none ends halfway.
  if (m.flicks.length > 20) m.flicks.shift();
}

/** The workspace is there: finish at once. */
export function hurry(m: Motion): void {
  m.pace = Math.max(m.pace, (1 - m.done) / HURRY);
}

function mark(m: Motion, speed: number): void {
  const last = m.trail[m.trail.length - 1];
  const far = last ? Math.hypot(m.x - last.x, m.y - last.y) : 0;
  // The brush was lifted, or stood still.
  let first = !last || far > 60 || m.now - last.at > PAUSE;
  if (!first && far < 5) return;
  let nx = -m.dy / speed, ny = m.dx / speed;
  // Nor does a brush turn back on itself: after a sharp turn it begins anew.
  first ||= nx * last.nx + ny * last.ny < -0.17;
  let wide = 9;
  if (!first) {
    // The bristles turn into a new direction little by little.
    const k = clamp(far / 26);
    nx = mix(last.nx, nx, k);
    ny = mix(last.ny, ny, k);
    const size = Math.hypot(nx, ny) || 1;
    nx /= size;
    ny /= size;
    wide = mix(last.wide, clamp(11 + speed * 0.016, 11, 32) + (m.dragged ? 9 : 0), clamp(far / 40));
  }
  const dry = clamp((speed - 650) / 2200, 0, 0.6) * (m.dragged ? 0.4 : 1);
  const way = first ? 0 : last.way + far;
  m.trail.push({ x: m.x, y: m.y, nx, ny, wide, dry, way, color: m.dragged, at: m.now, id: (last?.id ?? 0) + 1 });
  if (m.trail.length > LONGEST) m.trail.shift();
}

/** Moves everything on by `seconds`. Returns whether anything is still moving. */
export function step(m: Motion, seconds: number): boolean {
  // In real time, however few frames there are.
  if (m.done >= 0) m.done = Math.min(1, m.done + seconds * m.pace);
  const dt = Math.min(0.05, seconds), parts = Math.ceil(dt * 125);
  let moving = m.done >= 0;
  // Springs need small steps, and the trail of a fast pointer many points.
  for (let i = 0; i < parts; i++) moving = move(m, dt / parts) || moving;
  while (m.flicks.length && m.now - m.flicks[0] > FLICK) m.flicks.shift();
  while (m.trail.length && m.now - m.trail[0].at > 1.4) m.trail.shift();
  return moving || m.flicks.length > 0 || m.trail.length > 0;
}

function move(m: Motion, dt: number): boolean {
  m.now += dt;
  const busy = m.done >= 0;
  let moving = m.age < INTRO || m.now < m.refused + 0.9;
  const ease = (from: number, to: number, rate: number) => {
    if (Math.abs(to - from) < 5e-4) return to;
    moving = true;
    return mix(to, from, Math.exp(-rate * dt));
  };
  /** A weight on a spring: where it is, how fast, and where it wants to be. */
  const spring = (at: number, speed: number, to: number, pull: number, slow: number, close: number): [number, number] => {
    if (Math.abs(to - at) < close && Math.abs(speed) < close * 20) return [to, 0];
    moving = true;
    const now = speed + ((to - at) * pull - speed * slow) * dt;
    return [at + now * dt, now];
  };

  const { goal, pointer } = m;
  for (const part of ['full', 'long', 'thick', 'lean', 'rise'] as const) m[part] = ease(m[part], goal[part], 6);

  const painting = m.age < PAINTED;
  if (m.age < INTRO) m.age = Math.min(INTRO, m.age + dt * (m.secret ? 2.5 : 1));
  const follow = !!pointer && !m.secret && !busy && !painting;
  m.veil = ease(m.veil, m.secret && !busy && !painting ? 1 : 0, 6);
  if (painting) {
    // Touches down in the dot.
    if (m.age >= PAINTED) m.push = 14;
    const [x, y] = arrival(m);
    m.dx = (x - m.x) / dt;
    m.dy = (y - m.y) / dt;
    m.x = x;
    m.y = y;
  } else {
    [m.x, m.dx] = spring(m.x, m.dx, follow ? pointer.x : DOT[0] + 10 * m.veil, 190, 22, 0.05);
    [m.y, m.dy] = spring(m.y, m.dy, follow ? pointer.y : DOT[1] + 42 * m.veil, 190, 22, 0.05);
  }
  const speed = Math.hypot(m.dx, m.dy);
  // On its way to a pointer that has just come in, the brush is lifted.
  if (!follow) m.came = m.now;
  m.down = follow && (m.now - m.came > PAUSE || Math.hypot(pointer.x - m.x, pointer.y - m.y) < 40);
  if (m.down && speed > 20) mark(m, speed);

  // The hand goes ahead of the tip, and the bristles spring back when it stops.
  const base = rest(m), pull = 0.05 * Math.min(1, 1200 / (speed || 1));
  const cos = Math.cos(m.angle), sin = -Math.sin(m.angle);
  // Pushed towards the tip, the bristles give way less than to the side.
  const back = Math.min(0, m.dx * cos + m.dy * sin) * 0.7;
  [m.aheadX, m.handX] = spring(m.aheadX, m.handX, base.aheadX - 8 * m.veil + (m.dx - cos * back) * pull, 420, 20, 0.02);
  [m.aheadY, m.handY] = spring(m.aheadY, m.handY, base.aheadY - 6 * m.veil + (m.dy - sin * back) * pull, 420, 20, 0.02);
  const down = m.dragged ? 1 : follow ? 0.25 : painting && m.age > LANDED ? 0.5 : 0.75 * m.veil;
  [m.press, m.push] = spring(m.press, m.push, down, 380, 21, 0.001);
  m.press = clamp(m.press, -0.3, 1.3);
  // Leans so that most of the brush stays in the panel, and away from the form while it covers the dot.
  const held = follow ? m.lean * (1 + 0.3 * pointer.down) + 1.1 * Math.max(0, pointer.across) ** 1.5 : m.lean;
  m.angle = ease(m.angle, mix(held, 1.8, m.veil), 7);
  m.size = ease(m.size, 1 - 0.16 * m.veil, 7);
  return moving;
}
