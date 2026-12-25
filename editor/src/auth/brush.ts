import { clamp, dries, FLICK, hurry, INTRO, motion, painted, PAUSE, step, TRAIL, typed, type Mark, type Motion } from './brushMotion';
import { brush, chance, DOT, HAIRS, HEIGHT, LINE_WIDTH, mix, shapeOf, SIGNAL, stroke, trace, TURN, WIDTH, type Line } from './brushShape';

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

const smooth = (v: number) => (v < 0.5 ? 4 * v ** 3 : 1 - (2 - 2 * v) ** 3 / 2);
/** Lands a little too large and settles. */
const land = (v: number) => 1 + 2.7 * (v - 1) ** 3 + 1.7 * (v - 1) ** 2;
/** From the ink of the page to signal, for a color as `getComputedStyle` writes it. */
export const inksFrom = (color: string) => Array.from({ length: 33 }, (_, i) =>
  `rgb(${[255, 72, 35].map((b, k) => Math.round(mix(Number(color.match(/[\d.]+/g)![k]), b, i / 32)))})`);

/** The lines the brush left behind: `lines[1]` in color. Each dries at its own time, and breaks where the brush was fast. */
function trail(m: Motion): [Line[], Line[]] {
  const lines: [Line[], Line[]] = [[], []];
  // `to` is the last mark of the stroke that each mark belongs to.
  const marks = [...m.trail], to: Mark[] = [], tip = marks.at(-1);
  // The paint comes out of the tip.
  if (tip && m.down && m.now - tip.at < PAUSE) {
    marks.push({ ...tip, x: m.x, y: m.y, way: tip.way + Math.hypot(m.x - tip.x, m.y - tip.y) });
  }
  for (let i = marks.length - 1; i >= 0; i--) to[i] = marks[i + 1]?.way ? to[i + 1] : marks[i];
  for (let i = 0; i < TRAIL; i++) {
    const o = (i / (TRAIL - 1)) * 2 - 1, life = dries(i);
    let line: Line = [], color = false;
    const end = () => {
      if (line.length > 1) lines[+color].push(line);
      line = [];
    };
    marks.forEach((p, k) => {
      if (!p.way) end();
      // Round where the brush is, and uneven soon after it was lifted.
      const old = 0.4 + 0.6 * clamp((m.now - to[k].at) / PAUSE);
      const bare = p.way < 16 * chance(i + 5) || to[k].way - p.way < (17 * o * o + 6 * chance(i)) * old;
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
export function draw(g: CanvasRenderingContext2D, m: Motion, inks: string[]): void {
  const bad = m.now - m.refused;
  const hurt = clamp(bad / 0.05) * clamp(1 - bad / 0.9);
  const shake = bad < 0.6 ? Math.sin(bad * 48) * 13 * (1 - bad / 0.6) : 0;
  const ink = (lines: Line[], hot: number) => {
    if (!lines.length) return;
    g.beginPath();
    for (const line of lines) trace(g, line);
    g.strokeStyle = inks[Math.round(hot * 32)];
    g.lineWidth = LINE_WIDTH + hot * 0.5;
    g.stroke();
  };
  const radius = DOT[2] * land(clamp((m.age - INTRO + 0.5) / 0.4)) * (1 - 0.16 * m.veil - 0.1 * hurt)
    // The dot gives a little with every dab.
    * (1 + 0.07 * Math.sin(Math.PI * clamp((m.now - (m.flicks.at(-1) ?? -9)) / 0.16)));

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
    const sweep: Line[] = [];
    g.save();
    g.beginPath();
    for (let i = 0; i < 11; i++) {
      const y = base - 60 + i * 8, x = mix(left - 40, left + width + 90, over) - 12 - 50 * chance(i);
      g.rect(left - 20, y, Math.max(0, x - left + 20), 8.5);
      if (over < 1 && x > left) sweep.push([[x, y], [mix(x, tipX, 0.4 + 0.5 * chance(i + 50)), y]]);
    }
    g.clip();
    g.fillStyle = inks[0];
    let x = left;
    for (const { letter, width } of letters) {
      g.fillText(letter, x, base);
      x += width;
    }
    g.restore();
    ink(sweep, 0);
  }
  const k = ends ? smooth(clamp((s - 0.32) / 0.6)) : 0;
  const dotX = mix(DOT[0], left + width + 0.11 * em + stop, k), dotY = mix(DOT[1], base - stop, k ** 3);
  const paint = () => {
    g.beginPath();
    g.arc(dotX, dotY, Math.max(0, mix(radius, stop, k)), 0, TURN);
    g.fillStyle = SIGNAL;
    g.fill();
  };
  if (s === 1 || m.age === 0) return paint();

  const { hairs, metal, handle } = brush(m, {
    x: tipX, y: tipY, angle: mix(m.angle, m.lean + 0.2, go), size: mix(m.size, 1, go),
    aheadX: mix(m.aheadX, 45 * (1 - away), go), aheadY: mix(m.aheadY, 8, go), press: mix(m.press, 1 - away, go),
  });
  /** One side of the brush, the first or the last line of each part, from the tip to the end. */
  const edge = (i: 0 | -1) => [...hairs.at(i)!].reverse().concat(metal.at(-2 - i)!, handle.at(i)!);
  // Takes away what is behind the brush. The panel has no color of its own to paint with.
  const hide = (much: number) => {
    if (!much) return;
    g.beginPath();
    [...edge(0), ...edge(-1).reverse()].forEach(([x, y]) => g.lineTo(x, y));
    g.globalCompositeOperation = 'destination-out';
    g.globalAlpha = much;
    g.fill();
    g.globalAlpha = 1;
    g.globalCompositeOperation = 'source-over';
  };
  hide(1);
  paint();
  // The paint shines through the bristles only while the tip rests in it.
  hide(clamp(Math.max(2 * m.veil, (Math.hypot(tipX - dotX, tipY - dotY) - 15) / 25)));
  if (!m.flicks.length) ink(hairs, hurt);
  else {
    // A key runs from one side of the bristles to the other.
    hairs.forEach((line, i) => ink([line], Math.max(hurt, ...m.flicks.map((at) =>
      Math.exp(-((((m.now - at) / FLICK) * (HAIRS + 8) - 4 - i) ** 2) / 9)))));
  }
  ink([...metal, ...handle], hurt);
}

/**
 * Brings `canvas` to life, in the text color it has now: when that changes, start again. With `intro` the brush
 * comes in and paints; without it the first frame is the still picture.
 */
export function start(canvas: HTMLCanvasElement, { code, intro, secret }: { code?: number; intro: boolean; secret: boolean }): Live {
  const g = canvas.getContext('2d');
  if (!g) throw new Error('no canvas');
  const m = motion(code, intro, secret);
  // On a dark page the ink is light, and the dot keeps its color.
  const inks = inksFrom(getComputedStyle(canvas).color);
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
    draw(g, m, inks);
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
      across: clamp((x / wide) * 2, -1),
      down: clamp((y / high) * 2, -1),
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
