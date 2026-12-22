import { DOT, LINES, shapeOf, TURN, type Shape } from './ringShape';

/** Lines and dot are in place after this many seconds. */
export const INTRO = 1.95;
/** Between two lines. The ring looks the same after a turn of this much. */
const STEP = TURN / LINES;
/** Seconds of the last animation, and of what is left of it once the workspace is there. */
const DONE = 0.44, HURRY = 0.16;
const FASTEST = 14;

export interface Motion extends Shape {
  now: number;
  born: number;
  /** The shape it has, or is on its way to. */
  goal: Shape;
  /** How far the lines have moved along the ring, and until when they do. */
  flow: number;
  awake: number;
  rest: number;
  spin: number;
  speed: number;
  dragged: boolean;
  /** Where the pointer is, in the units of the drawing, and in the panel from -1 to 1. */
  pointer: { x: number; y: number; across: number; down: number } | null;
  across: number;
  down: number;
  /** How much the lines bend to the dot, and how far the ring is closed. */
  near: number;
  veil: number;
  secret: boolean;
  /** The dot and its speed. */
  x: number;
  y: number;
  dx: number;
  dy: number;
  /** When a key was pressed, while its pulse is on its way. */
  waves: number[];
  refused: number;
  /** From 0 to 1 while the lines run into the dot; -1 before. */
  done: number;
  pace: number;
}

export function motion(code: number | undefined, intro: boolean, secret = false): Motion {
  const goal = shapeOf(code);
  const born = intro ? 0 : -INTRO;
  return {
    ...goal, goal, now: 0, born, flow: 0, awake: intro ? INTRO + 0.6 : 0, rest: 0, spin: 0, speed: 0, dragged: false,
    pointer: null, across: 0, down: 0, near: 0, veil: 0, secret, x: DOT[0], y: DOT[1], dx: 0, dy: 0,
    waves: [], refused: -9, done: -1, pace: 1 / DONE,
  };
}

/** Something happened: let the lines flow for a while. Not for good, or it would need a pause button. */
export function stir(m: Motion): void {
  m.awake = Math.max(m.awake, m.now + 1.6);
}

export function typed(m: Motion): void {
  stir(m);
  m.waves.push(m.now);
  // More than anybody types while a pulse is on its way, so none ends halfway.
  if (m.waves.length > 20) m.waves.shift();
}

export function drag(m: Motion, by: number, seconds: number): void {
  const turn = by * 0.011;
  m.spin += turn;
  const speed = m.speed + (turn / Math.max(0.008, seconds) - m.speed) / 2;
  m.speed = Math.max(-FASTEST, Math.min(FASTEST, speed));
}

/** The workspace is there: finish at once. */
export function hurry(m: Motion): void {
  m.pace = Math.max(m.pace, (1 - m.done) / HURRY);
}

/** Moves everything on by `seconds`. Returns whether anything is still moving. */
export function step(m: Motion, seconds: number): boolean {
  const dt = Math.min(0.05, seconds);
  m.now += dt;
  let moving = m.now < m.born + INTRO || m.now < m.refused + 0.9;
  const ease = (from: number, to: number, rate: number) => {
    if (Math.abs(to - from) < 5e-4) return to;
    moving = true;
    return from + (to - from) * (1 - Math.exp(-rate * dt));
  };

  if (m.done >= 0) {
    // In real time, however few frames there are.
    m.done = Math.min(1, m.done + seconds * m.pace);
    moving = true;
  }
  const { goal, pointer } = m;
  m.long = ease(m.long, goal.long, 6);
  m.wide = ease(m.wide, goal.wide, 6);
  m.tilt = ease(m.tilt, goal.tilt, 6);
  m.twist = ease(m.twist, goal.twist, 6);
  m.pack = ease(m.pack, goal.pack, 6);

  if (m.now < m.awake) {
    const speed = 0.1 + m.veil * 0.5;
    m.flow += dt * speed;
    // Slows down from this speed to a place where the ring looks as it did at first.
    m.rest = Math.round((m.flow + speed / 2.5) / STEP) * STEP;
    moving = true;
  } else {
    m.flow = ease(m.flow, m.rest, 2.5);
    if (m.flow === m.rest) m.flow = m.rest = 0;
  }

  if (!m.dragged) {
    m.spin += m.speed * dt;
    m.speed = ease(m.speed, 0, 1.3);
    // An ellipse looks the same after half a turn.
    const half = Math.round(m.spin / Math.PI) * Math.PI;
    if (Math.abs(m.speed) < 0.6) m.spin = ease(m.spin, half, 1.6);
    if (m.spin === half && !m.speed) m.spin = 0;
  }

  const busy = m.done >= 0;
  const follow = !!pointer && !m.secret && !busy;
  m.near = ease(m.near, follow ? 1 : 0, 6);
  m.veil = ease(m.veil, m.secret && !busy ? 1 : 0, 5);
  m.across = ease(m.across, pointer ? pointer.across : 0, 4);
  m.down = ease(m.down, pointer ? pointer.down : 0, 4);

  const toX = follow ? DOT[0] + (pointer.x - DOT[0]) * 0.8 : DOT[0];
  const toY = follow ? DOT[1] + (pointer.y - DOT[1]) * 0.8 : DOT[1];
  if (Math.hypot(toX - m.x, toY - m.y, m.dx / 9, m.dy / 9) < 0.02) {
    m.x = toX;
    m.y = toY;
    m.dx = m.dy = 0;
  } else {
    m.dx += ((toX - m.x) * 90 - m.dx * 11) * dt;
    m.dy += ((toY - m.y) * 90 - m.dy * 11) * dt;
    m.x += m.dx * dt;
    m.y += m.dy * dt;
    moving = true;
  }

  while (m.waves.length && m.now - m.waves[0] > 1.7) m.waves.shift();
  return moving || m.waves.length > 0;
}
