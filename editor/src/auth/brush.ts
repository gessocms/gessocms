import { dries, FLICK, hurry, INTRO, motion, painted, step, TRAIL, typed, type Motion } from './brushMotion';
import { brush, chance, DOT, HAIRS, HEIGHT, LINE_WIDTH, shapeOf, SIGNAL, stroke, trace, TURN, WIDTH, type Line } from './brushShape';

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
  /** Twelve bits of the site's name; see `brushCode`. */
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

/** The lines the brush left behind: `lines[1]` in color. Each dries at its own time, and breaks where the brush was fast. */
function trail(m: Motion): [Line[], Line[]] {
  const lines: [Line[], Line[]] = [[], []];
  // Where the stroke of each mark begins and ends.
  const from: number[] = [], to: number[] = [];
  m.trail.forEach((p, i) => { from[i] = p.first || !i ? p.way : from[i - 1]; });
  for (let i = m.trail.length - 1; i >= 0; i--) to[i] = m.trail[i + 1]?.first === false ? to[i + 1] : m.trail[i].way;
  for (let i = 0; i < TRAIL; i++) {
    const o = (i / (TRAIL - 1)) * 2 - 1, life = dries(i);
    let line: Line = [], color = false;
    const end = () => {
      if (line.length > 1) lines[+color].push(line);
      line = [];
    };
    m.trail.forEach((p, k) => {
      if (p.first) end();
      const bare = p.way - from[k] < 16 * chance(i + 5) || to[k] - p.way < 17 * o * o + 6 * chance(i);
      if (bare || m.now - p.at > life || chance(i * 7 + ((p.id + i * 5) >> 3) * 3) < p.dry) return end();
      const at: Line[number] = [p.x + p.nx * p.wide * o, p.y + p.ny * p.wide * o];
      line.push(at);
      if (p.color !== color) {
        end();
        line.push(at);
        color = p.color;
      }
    });
    end();
  }
  return lines;
}

/** Draws one frame around the middle of the picture. */
export function draw(g: CanvasRenderingContext2D, m: Motion): void {
  const bad = m.now - m.refused;
  const hurt = clamp(bad / 0.05) * clamp(1 - bad / 0.9);
  const shake = bad < 0.6 ? Math.sin(bad * 48) * 13 * (1 - bad / 0.6) : 0;
  const ink = (lines: Line[], hot: number) => {
    if (!lines.length) return;
    g.beginPath();
    for (const line of lines) trace(g, line);
    g.strokeStyle = INKS[Math.round(hot * 32)];
    g.lineWidth = LINE_WIDTH + hot * 0.5;
    g.stroke();
  };
  const dot = (x: number, y: number, r: number) => {
    g.beginPath();
    g.arc(x, y, Math.max(0, r), 0, TURN);
    g.fillStyle = SIGNAL;
    g.fill();
  };
  const radius = DOT[2] * land(clamp((m.age - INTRO + 0.5) / 0.4)) * (1 - 0.16 * m.veil - 0.1 * hurt);

  // The last animation: to the left of the wordmark, over it, and away.
  const s = m.done, ends = s >= 0;
  const go = smooth(clamp(s / 0.3)), over = clamp((s - 0.24) / 0.5), away = clamp((s - 0.7) / 0.3) ** 2;
  const em = 92, base = 28, tight = 0.085 * em, stop = 0.145 * em;
  let left = 0, width = 0, tipX = m.x + shake, tipY = m.y;
  let letters: { letter: string; width: number }[] = [];
  if (ends) {
    // The wordmark as `.wordmark` in styles.css has it. The dot becomes its full stop.
    g.font = `700 ${em}px 'Helvetica Neue', Helvetica, sans-serif`;
    letters = [...'gesso'].map((letter) => ({ letter, width: g.measureText(letter).width - tight }));
    width = letters.reduce((sum, { width }) => sum + width, 0);
    left = -(width + 0.4 * em) / 2;
    tipX = mix(mix(m.x, left - 40, go), left + width + 90, over) + 700 * away;
    tipY = mix(m.y, 40 - 24 * Math.sin(over * Math.PI), go) - 500 * away;
  }

  ink(stroke(m, painted(m), ends ? go * 1.1 : 0), hurt);
  const [plain, colored] = trail(m);
  ink(plain, hurt);
  ink(colored, 1);

  if (ends && over) {
    // Uncovered bristle by bristle.
    const strips = 14, high = 8;
    const sweep: Line[] = [];
    g.save();
    g.beginPath();
    for (let i = 0; i < strips; i++) {
      const y = base - 76 + i * high, x = mix(left - 40, left + width + 90, over) - 12 - 50 * chance(i);
      g.rect(left - 20, y, Math.max(0, x - left + 20), high + 0.5);
      if (over < 1) sweep.push([[x, y], [x + 30, y], [mix(x, tipX, 0.9), y]]);
    }
    g.clip();
    g.fillStyle = INKS[0];
    let x = left;
    for (const { letter, width } of letters) {
      g.fillText(letter, x, base);
      x += width;
    }
    g.restore();
    ink(sweep, 0);
  }
  if (ends) {
    const k = smooth(clamp((s - 0.2) / 0.6));
    dot(mix(DOT[0], left + width + 0.11 * em + stop, k), mix(DOT[1], base - stop, k), mix(radius, stop, k));
  }
  if (s === 1 || m.age === 0) return;

  const { hairs, metal, handle } = brush(m, {
    x: tipX, y: tipY, angle: mix(m.angle, m.lean + 0.2, go), size: mix(m.size, 1, go),
    aheadX: mix(m.aheadX, 45 * (1 - away), go), aheadY: mix(m.aheadY, 8, go), press: mix(m.press, 1 - away, go),
  });
  // Takes away what is behind the brush. The panel has no color of its own to paint with.
  const hide = (much: number) => {
    g.beginPath();
    const round = [...hairs[0]].reverse().concat(handle[0], [...handle[handle.length - 1]].reverse(), hairs[HAIRS - 1]);
    round.forEach(([x, y]) => g.lineTo(x, y));
    g.globalCompositeOperation = 'destination-out';
    g.globalAlpha = much;
    g.fill();
    g.globalAlpha = 1;
    g.globalCompositeOperation = 'source-over';
  };
  hide(1);
  if (!ends) {
    dot(DOT[0], DOT[1], radius);
    if (m.veil) hide(m.veil);
  }
  if (!m.flicks.length) ink(hairs, hurt);
  else {
    // A key runs from one side of the bristles to the other.
    hairs.forEach((line, i) => ink([line], Math.max(hurt, ...m.flicks.map((at) =>
      Math.exp(-((((m.now - at) / FLICK) * (HAIRS + 8) - 4 - i) ** 2) / 9)))));
  }
  ink([...metal, ...handle], hurt);
}

/** Brings `canvas` to life. With `intro` the brush comes in and paints; without it the first frame is the still picture. */
export function start(canvas: HTMLCanvasElement, { code, intro, secret }: { code?: number; intro: boolean; secret: boolean }): Live {
  const g = canvas.getContext('2d');
  if (!g) throw new Error('no canvas');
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
    g.setTransform(scale, 0, 0, scale, (wide * dense) / 2, (high * dense) / 2);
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

  const place = (e: PointerEvent) => {
    const box = canvas.getBoundingClientRect();
    const x = e.clientX - box.left - wide / 2, y = e.clientY - box.top - high / 2;
    m.pointer = {
      x: x / fit(),
      y: y / fit(),
      across: Math.max(-1, Math.min(1, (x / wide) * 2)),
      down: Math.max(-1, Math.min(1, (y / high) * 2)),
    };
    wake();
  };
  canvas.addEventListener('pointermove', (e) => {
    if (e.isPrimary) place(e);
  }, listen);
  canvas.addEventListener('pointerdown', (e) => {
    if (!e.isPrimary || e.button) return;
    place(e);
    // Pressed down, the brush paints in color.
    m.dragged = true;
    canvas.setPointerCapture(e.pointerId);
  }, listen);
  // The focus stays in the form, and nothing gets selected.
  canvas.addEventListener('mousedown', (e) => e.preventDefault(), listen);
  for (const type of ['pointerup', 'pointercancel', 'pointerleave'] as const) {
    canvas.addEventListener(type, () => {
      if (type !== 'pointerup' && (type !== 'pointerleave' || !m.dragged)) m.pointer = null;
      if (type !== 'pointerleave') m.dragged = false;
      wake();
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
    secret: (on) => { if (on !== m.secret) { m.secret = on; wake(); } },
    refused: () => { m.refused = m.now; wake(); },
    shape: (next) => { m.goal = shapeOf(next); wake(); },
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
