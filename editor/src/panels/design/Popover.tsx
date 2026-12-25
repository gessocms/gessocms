import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useRef } from 'preact/hooks';
import type { Anchor } from './anchor';
import './bind.css';

const WIDTH = 320;

/**
 * A menu of `.bind-option` buttons beside its anchor, or at the bottom of a phone. The arrow keys
 * move through the options; Escape and a click outside close it. `filled` says that they are there.
 * With `beside` everything around it stays in use, and it closes when somebody goes on there.
 */
export function Popover({ label, anchor, filled, beside, close, children }: {
  label: string; anchor: Anchor; filled: boolean; beside?: boolean; close: () => void; children: ComponentChildren;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = dialog.current!;
    if (beside) el.show();
    else el.showModal();
    // Closed, and not only removed, it gives the focus back.
    return () => el.close();
  }, []);

  // On the screen, on the side of the anchor with more room.
  useLayoutEffect(() => {
    const el = dialog.current!;
    if (innerWidth <= 560) return el.removeAttribute('style');
    const { left, right = innerWidth } = anchor;
    const side = right + WIDTH + 16 <= innerWidth ? right + 8 : anchor.right && left >= WIDTH + 16 ? left - WIDTH - 8 : null;
    if (side !== null) {
      el.style.cssText = `left:${side}px;top:${Math.max(8, Math.min(anchor.top, innerHeight - el.offsetHeight - 8))}px`;
      return;
    }
    const below = innerHeight - anchor.bottom - 12;
    const above = anchor.top - 12;
    const up = below < 280 && above > below;
    el.style.left = Math.max(8, Math.min(left, innerWidth - WIDTH - 8)) + 'px';
    el.style.maxHeight = Math.max(200, Math.min(440, up ? above : below)) + 'px';
    el.style.top = up ? '' : Math.max(8, Math.min(anchor.bottom + 4, innerHeight - 208)) + 'px';
    el.style.bottom = up ? innerHeight - anchor.top + 4 + 'px' : '';
  }, [anchor]);

  // The arrow keys start at what is chosen now.
  useEffect(() => {
    const find = (query: string) => dialog.current!.querySelector<HTMLElement>(query);
    if (filled) (find('.bind-option[aria-current]') ?? find('.bind-option'))?.focus();
  }, [filled]);

  /** A click in the page moves the focus into its frame. Another window does not count. */
  const left = () => setTimeout(() => {
    const el = dialog.current;
    if (el?.open && !el.contains(document.activeElement)) close();
  });

  const move = (e: KeyboardEvent) => {
    if (beside && e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      return close();
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const at = document.activeElement as HTMLElement | null;
    if (at?.tagName === 'SELECT') return;
    const options = [...dialog.current!.querySelectorAll<HTMLElement>('.bind-option')];
    const by = e.key === 'ArrowDown' ? 1 : -1;
    const from = options.indexOf(at!);
    const next = options[from < 0 ? (by > 0 ? 0 : options.length - 1) : from + by];
    if (!next) return;
    e.preventDefault();
    next.focus();
  };
  return (
    <dialog
      ref={dialog}
      class="bind"
      aria-label={label}
      tabIndex={beside ? -1 : undefined}
      onFocusOut={beside ? left : undefined}
      onCancel={(e) => { e.preventDefault(); close(); }}
      onKeyDown={move}
      onPointerDown={(e) => {
        const r = dialog.current!.getBoundingClientRect();
        const inside = e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
        if (e.target === dialog.current && !inside) close();
      }}
    >
      {children}
    </dialog>
  );
}
