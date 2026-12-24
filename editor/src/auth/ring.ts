import { drag, hurry, INTRO, motion, step, stir, typed, type Motion } from './ringMotion';
import { DOT, HEIGHT, line, LINES, LINE_WIDTH, LOW, shapeOf, SIGNAL, TURN, WIDTH } from './ringShape';
import { t } from '../words';

/**
 * What the picture can be told about the form next to it. It gets no field and
 * no value, only that something happened, and never which key it was.
 */
export interface Live {
  /** A key in the name or email field. */
  typed(): void;
  /** Whether a field with a secret has the focus. */
  secret(on: boolean): void;
  refused(): void;
  /** Twelve bits of the site's name; see `ringCode`. */
  shape(code?: number): void;
  /** Runs the last animation, cut short when `open` says so, then calls `end`. */
  done(open: () => boolean, end: () => void): void;
  stop(): void;
}

const clamp = (v: number) => Math.max(0, Math.min(1, v));
const mix = (a: number, b: number, k: number) => a + (b - a) * k;
const smooth = (v: number) => (v < 0.5 ? 4 * v ** 3 : 1 - (2 - 2 * v) ** 3 / 2);
/** Lands a little too large and settles. */
const land = (v: number) => 1 + 2.7 * (v - 1) ** 3 + 1.7 * (v - 1) ** 2;
/** From ink to signal. */
const INKS = Array.from({ length: 33 }, (_, i) =>
  `rgb(${[[20, 255], [21, 72], [19, 35]].map(([a, b]) => Math.round(mix(a, b, i / 32)))})`);

/** Draws one frame around the middle of the ring. */
export function draw(g: CanvasRenderingContext2D, m: Motion): void {
  const age = m.now - m.born, bad = m.now - m.refused;
  const s = m.done * 1.4;
  const gone = smooth(clamp(s / 0.75));
  const hurt = clamp(1 - bad / 0.9);
  const shake = bad < 0.6 ? Math.sin(bad * 48) * 13 * (1 - bad / 0.6) : 0;
  const now = {
    long: m.long * (1 - 0.66 * m.veil),
    wide: m.wide * (1 + 0.5 * m.down * (1 - m.veil)) * (1 - 0.45 * m.veil),
    tilt: m.tilt + m.across * 0.16,
    twist: m.twist + m.spin + gone * 2.4,
    pack: m.pack,
  };
  const dot = (x: number, y: number, r: number) => {
    g.beginPath();
    g.arc(x, y, Math.max(0, r), 0, TURN);
    g.fillStyle = SIGNAL;
    g.fill();
  };
  const radius = DOT[2] * land(clamp((age - INTRO + 0.5) / 0.5)) * (1 - 0.18 * m.veil - 0.3 * hurt);
  const covered = m.veil > 0.5 && m.done < 0;
  if (covered) dot(m.x + shake, m.y, radius);

  for (let i = 0; i < LINES && gone < 1; i++) {
    const drawn = clamp((age - i * 0.009) / 0.6);
    if (!drawn) break;
    const at = (i / LINES) * TURN;
    let [x, y, rx, ry, turn] = line(now, at + m.flow);
    x += shake;
    let size = 1, hot = hurt * 0.9;
    for (const wave of m.waves) {
      const old = m.now - wave;
      const off = Math.abs(((((at - old * 4.2 + Math.PI) % TURN) + TURN) % TURN) - Math.PI);
      const force = Math.exp(-off * off / 0.09) * (1 - old / 1.7);
      size += 0.3 * force;
      hot = Math.max(hot, force * 1.5);
    }
    const pull = m.near * Math.exp(-((m.x - x) ** 2 + (m.y - y) ** 2) / 16200);
    x = mix(mix(x, m.x, pull * 0.34), m.x, gone);
    y = mix(mix(y, m.y, pull * 0.34), m.y, gone);
    size = (Math.min(1.4, size) + 0.2 * pull) * (1 - gone);
    hot = clamp(hot);
    g.beginPath();
    g.ellipse(x, y, Math.max(0.1, rx * size), Math.max(0.1, ry * size), turn, 0, TURN * smooth(drawn));
    if (drawn === 1) g.closePath();
    g.strokeStyle = INKS[Math.round(hot * 32)];
    g.lineWidth = LINE_WIDTH + hot * 0.5;
    g.stroke();
  }

  if (m.done < 0) {
    if (!covered) dot(m.x + shake, m.y, radius);
    return;
  }
  // The wordmark as `.wordmark` in styles.css has it. The dot becomes its full stop.
  const em = 92, base = 25, tight = 0.085 * em, stop = 0.145 * em;
  g.font = `700 ${em}px 'Helvetica Neue', Helvetica, sans-serif`;
  const letters = [...'gesso'].map((letter) => ({ letter, width: g.measureText(letter).width - tight }));
  const width = letters.reduce((sum, { width }) => sum + width, 0);
  let left = -(width + 0.4 * em) / 2;
  g.globalAlpha = clamp((s - 0.95) / 0.35);
  g.fillStyle = INKS[0];
  for (const { letter, width } of letters) {
    g.fillText(letter, left, base);
    left += width;
  }
  g.globalAlpha = 1;
  const k = smooth(clamp((s - 0.75) / 0.55));
  dot(mix(m.x, left + 0.11 * em + stop, k), mix(m.y, base - stop, k),
    mix(DOT[2] + 26 * Math.sin(Math.PI * clamp(s / 0.9)), stop, k));
}

/** Brings `canvas` to life. `intro` lays the lines one by one; without it the first frame is the still picture. */
export function start(canvas: HTMLCanvasElement, { code, intro, secret }: { code?: number; intro: boolean; secret: boolean }): Live {
  const g = canvas.getContext('2d');
  if (!g) throw new Error(t('auth.ring.no_canvas'));
  const m = motion(code, intro, secret);
  // The panel can be a fraction of a pixel larger than the canvas.
  const panel = canvas.parentElement!;
  const off = new AbortController();
  const listen = { signal: off.signal };
  let wide = 0, high = 0;
  let frame = 0, last = 0, seen = true;
  let ending: { open: () => boolean; end: () => void } | undefined;

  /** Pixels in a unit, the same as in the still picture. */
  const fit = () => Math.min(wide / WIDTH, high / HEIGHT);
  const paint = () => {
    // As sharp as the screen, but never more than 8 million pixels.
    const dense = Math.min(devicePixelRatio || 1, Math.sqrt(8e6 / (wide * high || 1)));
    const w = Math.floor(wide * dense), h = Math.floor(high * dense);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
      // Whole pixels of the screen, or the browser scales the picture and blurs it.
      canvas.style.width = `${w / dense}px`;
      canvas.style.height = `${h / dense}px`;
    }
    const scale = fit() * dense;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, w, h);
    g.setTransform(scale, 0, 0, scale, (wide * dense) / 2, (high * dense) / 2 + LOW * scale);
    draw(g, m);
  };
  const measure = () => {
    ({ width: wide, height: high } = panel.getBoundingClientRect());
    paint();
  };
  const finish = () => {
    const end = ending?.end;
    ending = undefined;
    end?.();
  };
  const tick = (time: number) => {
    frame = 0;
    const moving = step(m, last ? (time - last) / 1000 : 1 / 60);
    last = time;
    if (ending?.open()) hurry(m);
    paint();
    if (m.done === 1) finish();
    else if (moving) wake();
    else last = 0;
  };
  /** Draws until nothing moves. */
  const wake = () => {
    if (!frame && seen && !document.hidden && !off.signal.aborted) frame = requestAnimationFrame(tick);
  };
  const rest = () => {
    cancelAnimationFrame(frame);
    frame = last = 0;
  };
  const touch = () => {
    stir(m);
    wake();
  };

  const place = (e: PointerEvent) => {
    const box = canvas.getBoundingClientRect();
    const x = e.clientX - box.left - wide / 2, y = e.clientY - box.top - high / 2;
    m.pointer = {
      x: x / fit(),
      y: y / fit() - LOW,
      across: Math.max(-1, Math.min(1, (x / wide) * 2)),
      down: Math.max(-1, Math.min(1, (y / high) * 2)),
    };
    touch();
  };
  let grip = { x: 0, time: 0 };
  canvas.addEventListener('pointermove', (e) => {
    if (!e.isPrimary) return;
    place(e);
    if (!m.dragged) return;
    const x = m.pointer!.x;
    drag(m, x - grip.x, (e.timeStamp - grip.time) / 1000);
    grip = { x, time: e.timeStamp };
  }, listen);
  canvas.addEventListener('pointerdown', (e) => {
    if (!e.isPrimary || e.button) return;
    place(e);
    grip = { x: m.pointer!.x, time: e.timeStamp };
    m.dragged = true;
    m.speed = 0;
    canvas.setPointerCapture(e.pointerId);
  }, listen);
  // The focus stays in the form, and nothing gets selected.
  canvas.addEventListener('mousedown', (e) => e.preventDefault(), listen);
  for (const type of ['pointerup', 'pointercancel', 'pointerleave'] as const) {
    canvas.addEventListener(type, () => {
      // Held still before letting go: no momentum.
      if (type === 'pointerup' && m.dragged && performance.now() - grip.time > 120) m.speed = 0;
      if (type !== 'pointerup' && (type !== 'pointerleave' || !m.dragged)) m.pointer = null;
      if (type !== 'pointerleave') m.dragged = false;
      touch();
    }, listen);
  }
  document.addEventListener('visibilitychange', () => (document.hidden ? rest() : wake()), listen);

  const size = new ResizeObserver(measure);
  const sight = new IntersectionObserver((entries) => {
    seen = entries[entries.length - 1].isIntersecting;
    if (seen) wake();
    else rest();
  });
  size.observe(panel);
  sight.observe(canvas);
  measure();
  wake();

  return {
    typed: () => { typed(m); wake(); },
    secret: (on) => { if (on !== m.secret) { m.secret = on; touch(); } },
    refused: () => { m.refused = m.now; touch(); },
    shape: (next) => { m.goal = shapeOf(next); touch(); },
    done: (open, end) => {
      if (!seen || document.hidden) return end();
      ending = { open, end };
      m.done = 0;
      wake();
    },
    stop: () => {
      off.abort();
      rest();
      size.disconnect();
      sight.disconnect();
      finish();
      canvas.width = 0;
    },
  };
}
