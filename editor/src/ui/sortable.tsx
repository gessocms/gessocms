import type { JSX } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { t } from '../words';

/**
 * Move the cursor to something that the next drawing brings. It is there before
 * the next key arrives, so nobody types into the field they just left.
 */
export function useFocusNext(): (find: () => HTMLElement | null | undefined) => void {
  const wanted = useRef<(() => HTMLElement | null | undefined) | undefined>(undefined);
  useLayoutEffect(() => {
    const found = wanted.current?.();
    if (!found) return;
    wanted.current = undefined;
    found.focus();
  });
  return (find) => {
    wanted.current = find;
  };
}

/** Where a thing goes when it is let go at `y`, given the middle of every row in order. */
export function dropPlace(middles: number[], from: number, y: number): number {
  const over = middles.filter((middle) => middle < y).length;
  // The row itself leaves a gap that everything below it closes.
  return over > from ? over - 1 : over;
}

/** The same for tiles that wrap: the one under the pointer, or the nearest. */
export function dropTile(middles: { x: number; y: number }[], x: number, y: number): number {
  const far = middles.map((middle) => Math.hypot(middle.x - x, middle.y - y));
  return far.indexOf(Math.min(...far));
}

/**
 * Put the rows of a list in another order, by dragging a handle or with the
 * arrow keys on it. The rows are the children of the element with `list`. With
 * `tiles`, they stand beside each other and wrap.
 */
export function useSortable(count: number, move: (from: number, to: number) => void, tiles = false) {
  const list = useRef<HTMLElement>(null);
  const [drag, set] = useState<{ from: number; to: number }>();
  const latest = useRef(drag);
  const show = (next: typeof drag) => {
    latest.current = next;
    set(next);
  };
  const focusNext = useFocusNext();
  const middlesNow = () =>
    [...list.current!.children].slice(0, count).map((row) => {
      const { left, top, width, height } = row.getBoundingClientRect();
      return { x: left + width / 2, y: top + height / 2 };
    });
  /** How many tiles are in the first line. */
  const across = () => {
    const middles = middlesNow();
    return middles.filter(({ y }) => Math.abs(y - middles[0].y) < 4).length;
  };
  type Drag = Pick<JSX.IntrinsicElements['button'], 'onPointerDown' | 'onPointerMove' | 'onPointerUp' | 'onPointerCancel'>;
  const dragging = (at: number): Drag => ({
    onPointerDown(event) {
      if (event.button) return;
      event.preventDefault();
      event.currentTarget.focus();
      event.currentTarget.setPointerCapture(event.pointerId);
      show({ from: at, to: at });
    },
    onPointerMove(event) {
      if (!latest.current) return;
      const middles = middlesNow();
      const to = tiles ? dropTile(middles, event.clientX, event.clientY) : dropPlace(middles.map(({ y }) => y), at, event.clientY);
      if (to !== latest.current.to) show({ from: at, to });
      // Reach what is outside the window.
      if (event.clientY < 60) scrollBy(0, -12);
      else if (event.clientY > innerHeight - 40) scrollBy(0, 12);
    },
    onPointerUp() {
      const done = latest.current;
      show(undefined);
      if (done && done.from !== done.to) move(done.from, done.to);
    },
    onPointerCancel: () => show(undefined),
  });
  const handle = (at: number, name: string): JSX.IntrinsicElements['button'] & { 'data-handle': boolean } => ({
    ...dragging(at),
    type: 'button',
    class: 'sort-handle',
    'data-handle': true,
    title: t('ui.sortable.drag_or_press_an_arrow'),
    'aria-label': t('ui.sortable.move_of', { name, value: at + 1, count }),
    onKeyDown(event) {
      const line = tiles && event.key.startsWith('Arrow') ? across() : 1;
      const steps: Record<string, number> = { ArrowUp: at - line, ArrowDown: at + line, Home: 0, End: count - 1 };
      if (tiles) Object.assign(steps, { ArrowLeft: at - 1, ArrowRight: at + 1 });
      const to = steps[event.key];
      if (event.key === 'Escape' && latest.current) return show(undefined);
      if (to === undefined || to < 0 || to >= count || to === at) return;
      event.preventDefault();
      focusNext(() => list.current?.children[to]?.querySelector<HTMLElement>('[data-handle]'));
      move(at, to);
    },
  });
  /** For the class of a row: which one moves, and where the line goes. */
  const row = (at: number) =>
    !drag ? '' : drag.from === at ? 'is-moving' : drag.to === at ? (drag.to > drag.from ? 'drop-below' : 'drop-above') : '';
  return { list, handle, row, dragging };
}

export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}
