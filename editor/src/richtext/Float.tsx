import type { ComponentChildren, JSX } from 'preact';
import { useLayoutEffect, useRef } from 'preact/hooks';

export type Anchor = () => DOMRect | null | undefined;

type Props = JSX.IntrinsicElements['div'] & {
  at: Anchor;
  side?: 'top' | 'bottom';
  align?: 'center' | 'start';
  /** What it stays over from left to right, where there is room for it. */
  inside?: Anchor;
  children: ComponentChildren;
};

/**
 * A panel beside `at`, above everything else on the page and inside the window.
 * It follows its anchor while the page scrolls.
 */
export function Float({ at, side = 'top', align = 'center', inside, class: className = '', children, ...props }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const place = useRef(() => {});
  place.current = () => {
    const el = box.current;
    const anchor = at();
    if (!el) return;
    const view = window.visualViewport;
    const [width, height] = [view?.width ?? innerWidth, view?.height ?? innerHeight];
    const top = view?.offsetTop ?? 0;
    const gone = !anchor || anchor.bottom < top || anchor.top > top + height;
    el.style.visibility = gone ? 'hidden' : '';
    if (!anchor) return;
    const size = el.getBoundingClientRect();
    const above = anchor.top - size.height - 8;
    const below = anchor.bottom + 8;
    const fits = side === 'top' ? above >= top + 8 : below + size.height <= top + height - 8;
    let y = (side === 'top') === fits ? above : below;
    y = Math.max(top + 8, Math.min(y, top + height - size.height - 8));
    let x = align === 'center' ? anchor.left + (anchor.width - size.width) / 2 : anchor.left;
    const edge = inside?.();
    if (edge) x = Math.max(edge.left, Math.min(x, edge.right - size.width));
    el.style.top = `${Math.round(y)}px`;
    el.style.left = `${Math.round(Math.max(8, Math.min(x, width - size.width - 8)))}px`;
  };

  useLayoutEffect(() => {
    const el = box.current;
    const move = () => place.current();
    el?.showPopover?.();
    move();
    window.addEventListener('scroll', move, { capture: true, passive: true });
    window.addEventListener('resize', move);
    window.visualViewport?.addEventListener('resize', move);
    return () => {
      window.removeEventListener('scroll', move, { capture: true });
      window.removeEventListener('resize', move);
      window.visualViewport?.removeEventListener('resize', move);
    };
  }, []);
  useLayoutEffect(() => place.current());

  return (
    <div {...props} ref={box} popover="manual" class={`rt-float ${className}`}>
      {children}
    </div>
  );
}
