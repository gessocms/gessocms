import type { JSX } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';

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

/**
 * Put the rows of a list in another order, by dragging a handle or with the
 * arrow keys on it. The rows are the children of the element with `list`.
 */
export function useSortable(count: number, move: (from: number, to: number) => void) {
  const list = useRef<HTMLElement>(null);
  const [drag, set] = useState<{ from: number; to: number }>();
  const latest = useRef(drag);
  const show = (next: typeof drag) => {
    latest.current = next;
    set(next);
  };
  const focusNext = useFocusNext();
  const handle = (at: number, name: string): JSX.IntrinsicElements['button'] & { 'data-handle': boolean } => ({
    type: 'button',
    class: 'sort-handle',
    'data-handle': true,
    title: 'Drag, or press an arrow key',
    'aria-label': `Move ${name}, ${at + 1} of ${count}`,
    onPointerDown(event) {
      if (event.button) return;
      event.preventDefault();
      event.currentTarget.focus();
      event.currentTarget.setPointerCapture(event.pointerId);
      show({ from: at, to: at });
    },
    onPointerMove(event) {
      if (!latest.current) return;
      const middles = [...list.current!.children].slice(0, count).map((row) => {
        const { top, height } = row.getBoundingClientRect();
        return top + height / 2;
      });
      const to = dropPlace(middles, at, event.clientY);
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
    onKeyDown(event) {
      const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: count - 1 }[event.key];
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
  return { list, handle, row };
}

export function moved<T>(list: readonly T[], from: number, to: number): T[] {
  const next = [...list];
  next.splice(to, 0, ...next.splice(from, 1));
  return next;
}
