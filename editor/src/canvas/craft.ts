/**
 * The tools of Build that need the page under them: choosing several blocks, dragging a width, a
 * space or a column, "+" between two blocks, rulers, and the menu of a block. hands.ts loads it into
 * the sandbox once somebody builds. While something is dragged only its element changes; the page gets
 * the value once, at the end. Every handle is a slider for the arrow keys too.
 */
import { blockOf } from '../blocks/registry';
import { placeOf, type Place } from '../layers/acts';
import type { Node } from '../state/types';
import { t } from '../words';
import sheet from './craft.css?inline';
import type { Stage } from './stage';

export type Rect = Pick<DOMRect, 'left' | 'top' | 'right' | 'bottom'>;
const meet = (a: Rect, b: Rect) => a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
const holds = (a: Rect, b: Rect) => a.left <= b.left && a.right >= b.right && a.top <= b.top && a.bottom >= b.bottom;

/** The blocks a frame touches: beside each other, in the smallest box that has the whole frame in it. */
export function caught(root: Node, frame: Rect, rectOf: (id: string) => Rect | undefined): string[] {
  let box = root;
  for (;;) {
    const hit = box.children.flatMap((node) => {
      const r = rectOf(node.id);
      return r && meet(r, frame) ? [{ node, r }] : [];
    });
    const [only] = hit;
    if (hit.length !== 1 || !holds(only!.r, frame) || !only!.node.children.length || only!.node.kind === 'part') return hit.map(({ node }) => node.id);
    box = only!.node;
  }
}

export interface Snap { at: number; value?: string; name?: string }

/** The value to take for one that is dragged: a named one close to it, or an even step. */
export function snapped(raw: number, snaps: Snap[], near: number, step: number): Snap {
  const best = snaps.reduce<Snap | undefined>((a, b) => (Math.abs(b.at - raw) <= near && (!a || Math.abs(b.at - raw) < Math.abs(a.at - raw)) ? b : a), undefined);
  return best ?? { at: Math.round(raw / step) * step };
}

/** Columns after the line between `i` and the next was moved, in twelfths of all of them. */
export function columns(widths: number[], i: number, first: number, fine = false): number[] {
  const all = widths.reduce((sum, w) => sum + w, 0);
  const parts = widths.map((w) => Math.round((w / all) * 120) / 10);
  const both = parts[i]! + parts[i + 1]!;
  const step = fine ? 0.1 : 1;
  const own = Math.min(Math.max(Math.round((first / all) * 12 / step) * step, step), both - step);
  parts[i] = Math.round(own * 10) / 10;
  parts[i + 1] = Math.round((both - own) * 10) / 10;
  return parts;
}

const PARTS = [25, 100 / 3, 50, 200 / 3, 75, 100];
const RULER = 18;

interface Grip {
  key: string;
  label: string;
  /** The dragged value goes up to the right, or down. */
  way: 'x' | 'y';
  /** How far it goes for each pixel of the pointer. */
  by: number;
  value: number;
  max: number;
  /** What it covers, and where the handle is. */
  band?: Rect;
  spot: [x: number, y: number];
  snaps: Snap[];
  near: number;
  step: number;
  /** One step of an arrow key. */
  small: number;
  /** Styles for a value, of the block or of what is shown while it moves. */
  writes(to: Snap, fine: boolean): Record<string, string>;
  says(to: Snap): string;
}

export function craft(stage: Stage, root: ShadowRoot, say: (text: string) => void): { changed(): void; paint(): void } {
  const style = new CSSStyleSheet();
  style.replaceSync(sheet);
  root.adoptedStyleSheets = [...root.adoptedStyleSheets, style];
  const make = (name: string, attrs: Record<string, string> = {}) => {
    const el = document.createElement('div');
    el.className = name;
    for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
    return el;
  };
  const others = make('others');
  const grips = make('grips', { role: 'group', 'aria-label': t('canvas.craft.sizes_and_spaces_of_the') });
  const band = make('band');
  const frame = make('frame');
  const guide = make('guide');
  const badge = make('badge');
  const ruler = document.createElement('canvas');
  ruler.className = 'ruler';
  const plus = document.createElement('button');
  plus.className = 'plus';
  plus.type = 'button';
  // The keyboard has "/" and the menu for it.
  plus.tabIndex = -1;
  plus.setAttribute('aria-label', t('canvas.craft.add_something_here'));
  plus.title = t('canvas.craft.add_something_here');
  band.hidden = frame.hidden = guide.hidden = badge.hidden = ruler.hidden = plus.hidden = true;
  root.prepend(ruler, others, band, frame, guide, plus);
  root.append(grips, badge);

  let also: string[] = [];
  let rulers = false;
  let shown: Grip[] = [];
  let going: { grip: Grip; el: HTMLElement; was: string; to: Snap; from: number; frame: number; fine: boolean; timer?: ReturnType<typeof setTimeout> } | null = null;

  const zoom = () => parseFloat(stage.ui.style.getPropertyValue('--z')) || 1;
  const active = () => {
    const { tree, editable, design, direct, writing } = stage.now();
    return !!tree && editable && design && !direct && !writing;
  };
  const rectOf = (id: string) => {
    const el = stage.find(id);
    return el ? stage.box(el) : undefined;
  };
  const put = (el: HTMLElement, r: Rect) => {
    el.hidden = false;
    Object.assign(el.style, { left: r.left + 'px', top: r.top + 'px', width: r.right - r.left + 'px', height: r.bottom - r.top + 'px' });
  };

  /** The spaces of the site in pixels, read once for each look of it. */
  let read = { key: '', list: [] as Snap[] };
  function spaces(): Snap[] {
    const at = stage.page.querySelector<HTMLElement>('[style*="--site-space-"]');
    const key = at?.getAttribute('style') + ' ' + innerWidth;
    if (!at || key === read.key) return at ? read.list : [];
    const probe = make('');
    probe.style.cssText = 'position:absolute;visibility:hidden';
    at.append(probe);
    const list = [...at.style].filter((name) => name.startsWith('--site-space-')).map((name) => {
      probe.style.width = `var(${name})`;
      return { at: probe.getBoundingClientRect().width, value: `var(${name})`, name: name.slice(13).toUpperCase() };
    });
    probe.remove();
    read = { key, list: [{ at: 0, value: '0px' }, ...list.filter((each) => each.at)] };
    return read.list;
  }

  const px = (text: string) => parseFloat(text) || 0;
  const pixels = (to: Snap) => (to.name ? t('canvas.craft.px', { name: to.name, count: Math.round(to.at) }) : t('canvas.craft.px_2', { round: Math.round(to.at) }));

  /** What can be dragged at a block. */
  function gripsOf(at: Place, el: HTMLElement): Grip[] {
    const { node, parent } = at;
    const z = zoom();
    const r = stage.box(el);
    const css = getComputedStyle(el);
    // One line of text is this low where the page is shown small. How high it is depends on the fonts of the computer.
    if (r.width < 40 * z || r.height < 6 * z || node.kind === 'part') return [];
    const list: Grip[] = [];
    const near = 5 * z;
    const space = (key: string, label: string, way: 'x' | 'y', by: number, value: number, area: Rect, spot: [number, number]): Grip => ({
      key, label, way, by, value, max: 400, band: area, spot, snaps: spaces(), near, step: 4, small: 1,
      writes: (to) => ({ [key]: to.value ?? Math.round(to.at) + 'px' }), says: pixels,
    });
    const middle = (r.left + r.right) / 2;
    const box = !!blockOf(node.kind)?.box;
    if (box && r.height >= 40 * z) {
      const [pt, pr, pb, pl] = [px(css.paddingTop), px(css.paddingRight), px(css.paddingBottom), px(css.paddingLeft)];
      // A third of the way down, so the handle of the width stays free.
      const side = r.top + r.height * 0.3;
      list.push(
        space('padding-top', t('canvas.craft.space_inside_above'), 'y', 1, pt, { ...rect(r), bottom: r.top + pt }, [middle, r.top + Math.max(pt / 2, 8 * z)]),
        space('padding-right', t('canvas.craft.space_inside_on_the_right'), 'x', -1, pr, { ...rect(r), left: r.right - pr }, [r.right - Math.max(pr / 2, 8 * z), side]),
        space('padding-bottom', t('canvas.craft.space_inside_below'), 'y', 1, pb, { ...rect(r), top: r.bottom - pb }, [middle, r.bottom - Math.max(pb / 2, 8 * z)]),
        space('padding-left', t('canvas.craft.space_inside_on_the_left'), 'x', 1, pl, { ...rect(r), right: r.left + pl }, [r.left + Math.max(pl / 2, 8 * z), side]),
      );
    } else if (!box) {
      const mb = px(css.marginBottom);
      list.push(space('margin-bottom', t('canvas.craft.space_below_it'), 'y', 1, mb, { ...rect(r), top: r.bottom, bottom: r.bottom + mb }, [r.left + r.width / 4, r.bottom + Math.max(mb / 2, 7 * z)]));
    }
    // Between the first two of a row or a stack.
    const kids = node.children.map(({ id }) => rectOf(id)).filter((each): each is DOMRect => !!each?.width);
    const [a, b] = kids;
    const grid = css.display.endsWith('grid');
    if (box && a && b && (grid || css.display.endsWith('flex'))) {
      const row = b.left >= a.right - 1;
      const value = px(row ? css.columnGap : css.rowGap);
      const area = row ? { left: a.right, right: b.left, top: Math.min(a.top, b.top), bottom: Math.max(a.bottom, b.bottom) } : { left: a.left, right: a.right, top: a.bottom, bottom: b.top };
      list.push(space('gap', t('canvas.craft.space_between_its_blocks'), row ? 'x' : 'y', 1, value, area, [row ? (a.right + b.left) / 2 : area.left + (area.right - area.left) * 0.75, row ? area.top + (area.bottom - area.top) * 0.75 : (a.bottom + b.top) / 2]));
    }
    const tracks = grid ? css.gridTemplateColumns.split(' ').map(px).filter(Boolean) : [];
    if (tracks.length > 1 && tracks.length <= 6) {
      const gap = px(css.columnGap);
      let x = r.left + px(css.paddingLeft) + px(css.borderLeftWidth);
      for (let i = 0; i < tracks.length - 1; i++) {
        x += tracks[i]!;
        const both = tracks[i]! + tracks[i + 1]!;
        const fr = (to: Snap, fine: boolean) => columns(tracks, i, to.at, fine);
        list.push({
          key: 'column' + i, label: t('canvas.craft.line_between_column_and', { left: i + 1, right: i + 2 }), way: 'x', by: 1, value: tracks[i]!, max: both, spot: [x + gap / 2, r.top + r.height / 2],
          snaps: [], near: 0, step: 1, small: tracks.reduce((sum, w) => sum + w, 0) / 12,
          writes: (to, fine) => ({ 'grid-template-columns': fr(to, fine).map((n) => `minmax(0, ${n}fr)`).join(' ') }),
          says: (to) => { const now = fr(to, false); return t('canvas.craft.to_of_12', { left: now[i]!, right: now[i + 1]! }); },
        });
        x += gap;
      }
    }
    if (parent.kind !== 'page' && node.kind !== 'section') {
      const around = el.parentElement!;
      const outer = getComputedStyle(around);
      const wide = around.clientWidth - px(outer.paddingLeft) - px(outer.paddingRight);
      const flex = outer.display.endsWith('flex') && !outer.flexDirection.startsWith('column');
      const own = (node.style as Record<string, string> | undefined)?.[flex ? 'flex' : 'width'] ?? '';
      const fixed = /px$/.test(own);
      const inPercent = (n: number) => (n / wide) * 100;
      const left = around.getBoundingClientRect().left + px(outer.paddingLeft);
      const centred = Math.abs(r.left - left - (left + wide - r.right)) < 2 && r.width < wide - 8;
      const beside = parent.children.filter((other) => other !== node).flatMap(({ id }) => rectOf(id)?.width ?? []);
      if (wide > 0) list.push({
        key: 'width', label: t('canvas.craft.width'), way: 'x', by: centred ? 2 : 1, value: r.width, max: wide, spot: [r.right, r.top + r.height / 2],
        snaps: [...PARTS.map((part) => ({ at: (wide * part) / 100, value: `${Math.round(part * 1000) / 1000}%`, name: `${Math.round(part)} %` })), ...beside.map((at) => ({ at, name: t('canvas.craft.as_beside_it') }))],
        near: 6 * z, step: fixed ? 1 : wide / 100, small: fixed ? 1 : wide / 100,
        writes: (to) => {
          const value = to.value ?? (fixed ? Math.round(to.at) + 'px' : `${Math.round(inPercent(to.at) * 10) / 10}%`);
          return { [flex ? 'flex' : 'width']: flex ? `0 1 ${value}` : value };
        },
        says: (to) => `${to.name && !to.value ? to.name + ', ' : ''}${Math.round(inPercent(to.at))} %, ${Math.round(to.at)} px`,
      });
    }
    return list;
  }
  const rect = ({ left, top, right, bottom }: Rect): Rect => ({ left, top, right, bottom });

  const selected = () => {
    const { tree, id } = stage.now();
    const at = active() && !also.length && tree ? placeOf(tree, id) : undefined;
    const el = at && stage.find(at.node.id);
    return at && el instanceof HTMLElement ? { at, el } : undefined;
  };

  function putGrips(): void {
    const on = selected();
    shown = on ? gripsOf(on.at, on.el) : [];
    const z = zoom();
    const old = new Map([...grips.children].map((el) => [(el as HTMLElement).dataset.key, el as HTMLElement]));
    grips.hidden = !shown.length;
    shown.forEach((grip) => {
      let el = old.get(grip.key);
      old.delete(grip.key);
      if (!el) {
        el = make('grip', { role: 'slider', tabindex: '0', 'aria-valuemin': '0', 'data-way': grip.way });
        el.dataset.key = grip.key;
        grips.append(el);
      }
      const now = { at: grip.value, ...grip.snaps.find((each) => Math.abs(each.at - grip.value) < 0.5) };
      el.dataset.way = grip.way;
      el.dataset.kind = grip.key.replace(/[-\d].*/, '');
      for (const [name, value] of Object.entries({ 'aria-label': grip.label, title: `${grip.label}: ${grip.says(now)}`, 'aria-valuemax': '' + Math.round(grip.max), 'aria-valuenow': '' + Math.round(grip.value), 'aria-valuetext': grip.says(now) })) {
        if (el.getAttribute(name) !== value) el.setAttribute(name, value);
      }
      el.style.transform = `translate(${grip.spot[0]}px,${grip.spot[1]}px) scale(${z}) translate(-50%,-50%)`;
    });
    old.forEach((el) => el.remove());
  }
  const gripAt = (target: EventTarget | null) => {
    const el = target instanceof Element ? target.closest<HTMLElement>('.grip') : null;
    const grip = el && el.closest('.grips') && shown.find(({ key }) => key === el.dataset.key);
    return grip ? { el: el!, grip } : undefined;
  };

  /** Show a value at the element alone. */
  function show(raw: number, exact = false): void {
    if (!going) return;
    const { grip, el, fine } = going;
    const n = Math.min(Math.max(raw, 0), grip.max);
    going.to = fine || exact ? { at: fine ? Math.round(n) : n } : snapped(n, grip.snaps, grip.near, grip.step);
    for (const [prop, value] of Object.entries(grip.writes(going.to, fine))) el.style.setProperty(prop, value);
    const said = grip.says(going.to);
    badge.textContent = said;
    badge.hidden = false;
    // Where it is now, with the new value in force.
    putGrips();
    const now = shown.find(({ key }) => key === grip.key);
    const slider = grips.querySelector(`[data-key="${grip.key}"]`);
    slider?.setAttribute('aria-valuetext', said);
    slider?.setAttribute('aria-valuenow', '' + Math.round(going.to.at));
    if (!now) return;
    if (now.band) put(band, now.band);
    // The frame around the block goes along. The bar would only be in the way.
    root.host.classList.add('dragging');
    const sel = document.getElementById('sel');
    if (sel) put(sel, stage.framed(el));
    guide.hidden = !(grip.key === 'width' && going.to.name);
    if (!guide.hidden) Object.assign(guide.style, { left: now.spot[0] + 'px' });
    const z = zoom();
    badge.style.transform = `translate(${Math.min(now.spot[0] + 12 * z, innerWidth - badge.offsetWidth * z - 4)}px,${Math.max(now.spot[1] + 10 * z, 4)}px) scale(${z})`;
  }
  function hold(grip: Grip, from: number, fine: boolean): void {
    const on = selected();
    if (on) going = { grip, el: on.el, was: on.el.style.cssText, to: { at: grip.value }, from, frame: 0, fine };
  }
  function end(keep: boolean): void {
    const last = going;
    if (!last) return;
    going = null;
    clearTimeout(last.timer);
    cancelAnimationFrame(last.frame);
    badge.hidden = band.hidden = guide.hidden = true;
    root.host.classList.remove('dragging');
    const { id } = stage.now();
    if (keep && id && Math.abs(last.to.at - last.grip.value) > 0.4) {
      stage.send({ what: 'style', id, writes: Object.entries(last.grip.writes(last.to, last.fine)).map(([prop, value]) => ({ prop, value })) });
    } else {
      last.el.style.cssText = last.was;
      if (!keep) say(t('canvas.craft.it_stays_as_it_was'));
    }
    putGrips();
  }

  grips.addEventListener('pointerdown', (e) => {
    const on = gripAt(e.target);
    if (!on || e.button) return;
    e.preventDefault();
    e.stopPropagation();
    end(true);
    plus.hidden = true;
    const { el, grip } = on;
    el.focus();
    el.setPointerCapture(e.pointerId);
    hold(grip, grip.way === 'x' ? e.clientX : e.clientY, e.altKey);
    let at = 0;
    const move = (m: PointerEvent) => {
      if (!going) return;
      at = grip.way === 'x' ? m.clientX : m.clientY;
      going.fine = m.altKey;
      going.frame ||= requestAnimationFrame(() => {
        if (!going) return;
        going.frame = 0;
        show(grip.value + (at - going.from) * grip.by);
      });
    };
    const stop = (keep: boolean) => () => {
      el.removeEventListener('pointermove', move);
      if (at && going?.frame) cancelAnimationFrame(going.frame), (going.frame = 0), show(grip.value + (at - going.from) * grip.by);
      end(keep);
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', stop(true), { once: true });
    el.addEventListener('pointercancel', stop(false), { once: true });
  });
  grips.addEventListener('keydown', (e) => {
    const on = gripAt(e.target);
    if (!on) return;
    if (e.key === 'Escape' && going) return e.preventDefault(), e.stopPropagation(), end(false);
    const dir = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
    if (!dir || e.altKey || e.metaKey || e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    if (going?.grip.key !== on.grip.key) end(true), hold(on.grip, 0, false);
    if (!going) return;
    show(going.to.at + dir * on.grip.small * (e.shiftKey ? 10 : 1), true);
    // One step to undo for a run of keys.
    clearTimeout(going.timer);
    going.timer = setTimeout(() => end(true), 500);
  });
  grips.addEventListener('focusout', () => going?.timer && end(true));
  grips.addEventListener('pointerover', (e) => {
    const on = !going && gripAt(e.target);
    if (on && on.grip.band) put(band, on.grip.band);
  });
  grips.addEventListener('pointerout', () => {
    if (!going) band.hidden = true;
  });

  // --- several blocks -------------------------------------------------------

  let begun: { x: number; y: number; scroll: number; on: boolean; add: boolean } | null = null;
  let quiet = false;
  const frameNow = (e: PointerEvent): Rect => {
    const y = begun!.y + begun!.scroll - scrollY;
    return { left: Math.min(begun!.x, e.clientX), right: Math.max(begun!.x, e.clientX), top: Math.min(y, e.clientY), bottom: Math.max(y, e.clientY) };
  };
  const choose = (ids: string[]) => {
    const one = stage.now().id;
    // The first one keeps its tools.
    const list = one && ids.includes(one) ? [one, ...ids.filter((id) => id !== one)] : ids;
    if (list.length) stage.send({ what: 'also', ids: list });
  };
  addEventListener('pointerdown', (e) => {
    quiet = false;
    if (e.button || e.pointerType !== 'mouse' || !active() || !(e.target instanceof Element) || !(stage.page.contains(e.target) || e.target === document.documentElement || e.target === document.body)) return;
    begun = { x: e.clientX, y: e.clientY, scroll: scrollY, on: false, add: e.shiftKey || e.metaKey || e.ctrlKey };
  }, true);
  addEventListener('pointermove', (e) => {
    if (!begun) return;
    if (!begun.on && Math.hypot(e.clientX - begun.x, e.clientY - begun.y) < 6 * zoom()) return;
    begun.on = true;
    plus.hidden = true;
    put(frame, frameNow(e));
  });
  addEventListener('pointerup', (e) => {
    const { tree, id } = stage.now();
    if (begun?.on && tree) {
      quiet = true;
      const ids = caught(tree, frameNow(e), rectOf);
      choose([...new Set([...(begun.add ? [id, ...also].filter((each): each is string => !!each) : []), ...ids])]);
    }
    begun = null;
    frame.hidden = true;
  });
  addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !begun?.on) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    begun = null;
    quiet = frame.hidden = true;
  }, true);
  stage.page.addEventListener('dragstart', (e) => active() && e.preventDefault());
  addEventListener('click', (e) => {
    const stop = () => (e.preventDefault(), e.stopImmediatePropagation());
    if (quiet) return (quiet = false), stop();
    const id = active() && (e.shiftKey || e.metaKey || e.ctrlKey) && e.target instanceof Element && stage.page.contains(e.target) ? stage.at(e.target) : null;
    if (!id) return;
    stop();
    const all = [stage.now().id, ...also].filter((each): each is string => !!each);
    const rest = all.includes(id) ? all.filter((each) => each !== id) : [...all, id];
    if (rest.length) stage.send({ what: 'also', ids: rest });
  }, true);

  function putOthers(): void {
    const list = active() ? also : [];
    while (others.children.length > list.length) others.lastChild!.remove();
    while (others.children.length < list.length) others.append(make('other'));
    list.forEach((id, i) => {
      const [el, r] = [others.children[i] as HTMLElement, rectOf(id)];
      if (r) put(el, r);
      else el.hidden = true;
    });
  }

  // --- "+" between two blocks -------------------------------------------------

  let before = '';
  stage.page.addEventListener('mousemove', (e) => {
    if (begun?.on || going || e.buttons) return;
    const { tree } = stage.now();
    const at = active() ? placeOf(tree!, stage.at(e.target)) : undefined;
    const z = zoom();
    before = '';
    const own = at && rectOf(at.node.id);
    // The closest edge of the block, or of one around it, that another one stands at.
    for (const node of at ? [at.node, ...at.around.slice(1).reverse()] : []) {
      const place = placeOf(tree!, node.id)!;
      const r = rectOf(node.id);
      const [last, next] = [place.parent.children[place.index - 1], place.parent.children[place.index + 1]];
      if (!r) continue;
      const above = last && rectOf(last.id);
      const below = next && rectOf(next.id);
      const between = (a: Rect, b: Rect, id: string): boolean => {
        const beside = b.left >= a.right - 1;
        // A click in the middle of a low line is for the line, however small the page is shown.
        const near = Math.min(9 * z, (beside ? own!.right - own!.left : own!.bottom - own!.top) / 4);
        const line = beside ? (a.right + b.left) / 2 : (a.bottom + b.top) / 2;
        const edge = beside ? Math.min(Math.abs(e.clientX - a.right), Math.abs(e.clientX - b.left)) : Math.min(Math.abs(e.clientY - a.bottom), Math.abs(e.clientY - b.top));
        if (edge > near) return false;
        before = id;
        const [x, y] = beside ? [line, Math.min(Math.max(e.clientY, a.top), a.bottom)] : [(a.left + a.right) / 2, line];
        plus.style.transform = `translate(${x}px,${y}px) scale(${z}) translate(-50%,-50%)`;
        return true;
      };
      if ((above && between(above, r, node.id)) || (below && between(r, below, next.id))) break;
    }
    plus.hidden = !before;
  });
  plus.addEventListener('click', () => before && stage.send({ what: 'add', id: before, above: true, search: true }));

  // --- the menu, and how large the page is ------------------------------------

  addEventListener('contextmenu', (e) => {
    // Words that are marked, or being written, have the menu of the browser.
    if (!active() || !(getSelection()?.isCollapsed ?? true)) return;
    const id = stage.at(e.target) ?? stage.now().id;
    if (!id) return;
    e.preventDefault();
    stage.send({ what: 'menu', id, x: e.clientX, y: e.clientY });
  });
  let turned = 0;
  addEventListener('wheel', (e) => {
    if (!(e.ctrlKey || e.metaKey) || !active()) return;
    e.preventDefault();
    turned += e.deltaY;
    if (Math.abs(turned) < 40) return;
    stage.send({ what: 'zoom', by: turned < 0 ? 1 : -1 });
    turned = 0;
  }, { passive: false });

  // --- rulers -----------------------------------------------------------------

  function putRulers(): void {
    ruler.hidden = !rulers || !active();
    if (ruler.hidden) return;
    const z = zoom();
    const [w, h, size] = [innerWidth, innerHeight, RULER * z];
    const sharp = devicePixelRatio;
    if (ruler.width !== Math.round(w * sharp) || ruler.height !== Math.round(h * sharp)) Object.assign(ruler, { width: Math.round(w * sharp), height: Math.round(h * sharp) });
    const ink = ruler.getContext('2d')!;
    // As a colour for this theme. A drawing cannot read the names itself.
    const colour = (name: string) => ((ruler.style.color = `var(${name})`), getComputedStyle(ruler).color);
    ink.setTransform(sharp, 0, 0, sharp, 0, 0);
    ink.clearRect(0, 0, w, h);
    ink.fillStyle = colour('--surface');
    ink.fillRect(0, 0, w, size);
    ink.fillRect(0, 0, size, h);
    const id = stage.now().id;
    const r = id && rectOf(id);
    if (r) {
      ink.fillStyle = colour('--wash-strong');
      ink.fillRect(Math.max(r.left, size), 0, r.right - Math.max(r.left, size), size);
      ink.fillRect(0, Math.max(r.top, size), size, r.bottom - Math.max(r.top, size));
    }
    ink.strokeStyle = colour('--line');
    ink.fillStyle = colour('--muted');
    ink.lineWidth = z;
    ink.font = `${9 * z}px system-ui,sans-serif`;
    const step = z > 1.6 ? 200 : 100;
    ink.beginPath();
    for (let x = 0; x <= w; x += step / 10) {
      const big = x % step === 0;
      ink.moveTo(x, size);
      ink.lineTo(x, big ? 0 : size * 0.7);
      if (big) ink.fillText('' + x, x + 3 * z, 9 * z);
    }
    for (let y = Math.floor(scrollY / step) * step; y <= scrollY + h; y += step / 10) {
      const big = Math.round(y) % step === 0;
      ink.moveTo(size, y - scrollY);
      ink.lineTo(big ? 0 : size * 0.7, y - scrollY);
      if (!big) continue;
      ink.save();
      ink.translate(9 * z, y - scrollY - 3 * z);
      ink.rotate(-Math.PI / 2);
      ink.fillText('' + y, 0, 0);
      ink.restore();
    }
    ink.stroke();
    ink.fillStyle = colour('--surface');
    ink.fillRect(0, 0, size, size);
  }

  addEventListener('message', ({ source, data }: MessageEvent) => {
    if (source !== parent || data?.type !== 'gesso:also') return;
    also = Array.isArray(data.ids) ? data.ids.filter((id: unknown) => typeof id === 'string') : [];
    rulers = data.rulers === true;
    paint();
  });
  stage.send({ what: 'bench' });

  function paint(): void {
    if (!active()) plus.hidden = band.hidden = true;
    if (!going) putGrips();
    putOthers();
    putRulers();
  }
  return {
    changed() {
      // Somebody else changed the page, or this did. Nothing is dragged on an element that is gone.
      if (going && !going.el.isConnected) end(false);
      paint();
    },
    paint,
  };
}
