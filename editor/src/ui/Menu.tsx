import type { ComponentChildren } from 'preact';
import { useId, useRef, useState } from 'preact/hooks';
import type { ButtonProps } from './controls';
import { Button } from './controls';
import './menu.css';

/**
 * A button with a list of actions, or with a small form, that opens above
 * everything else. It closes on a choice, on Escape and on a click elsewhere.
 * A control inside with `data-stay` leaves it open.
 */
export function Menu({
  label,
  children,
  panel,
  onOpen,
  ...button
}: Omit<ButtonProps, 'label'> & {
  label: ComponentChildren;
  /** It holds a form: Tab moves inside it, and the arrow keys belong to its fields. */
  panel?: boolean;
  onOpen?: () => void;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  // Some entries show only on a phone. Older browsers cannot tell, and keep them all.
  const inside = () =>
    Array.from(box.current?.querySelectorAll<HTMLElement>('button:not(:disabled), a[href], input:not(:disabled), select, textarea') ?? [])
      .filter((entry) => entry.checkVisibility?.() ?? true);

  function place() {
    const [from, to] = [trigger.current!.getBoundingClientRect(), box.current!];
    const { offsetWidth: width, offsetHeight: height } = to;
    const [right, bottom] = [document.documentElement.clientWidth, innerHeight];
    const below = from.bottom + 4 + height <= bottom - 8 || from.top < height;
    to.style.left = Math.max(8, Math.min(from.left + width > right - 8 ? from.right - width : from.left, right - width - 8)) + 'px';
    to.style.top = Math.max(8, below ? Math.min(from.bottom + 4, bottom - height - 8) : from.top - height - 4) + 'px';
  }
  return (
    <>
      <Button
        {...button}
        ref={trigger}
        aria-haspopup={panel ? 'dialog' : true}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => box.current?.togglePopover()}
        onKeyDown={(event) => {
          if (event.key !== 'ArrowDown' || panel) return;
          event.preventDefault();
          box.current?.showPopover();
        }}
      >
        {label}
      </Button>
      <div
        ref={box}
        id={id}
        popover="auto"
        class={panel ? 'menu menu-panel' : 'menu'}
        role={panel ? 'dialog' : undefined}
        aria-label={panel ? button['aria-label'] ?? (typeof label === 'string' ? label : undefined) : undefined}
        onToggle={(event) => {
          const now = (event as unknown as ToggleEvent).newState === 'open';
          setOpen(now);
          if (!now) return;
          onOpen?.();
          requestAnimationFrame(() => {
            if (!box.current?.isConnected) return;
            place();
            // Whoever is quicker than the frame is in the list already, and stays where they went.
            if (!box.current.contains(document.activeElement)) inside()[0]?.focus();
          });
        }}
        onClick={(event) => {
          const target = event.target as Element;
          if (target.closest('[data-stay]') || !target.closest('button, a')) return;
          if (panel && !target.closest('[data-close]')) return;
          box.current?.hidePopover();
        }}
        onKeyDown={(event) => {
          if (panel) return;
          const all = inside();
          const at = all.indexOf(document.activeElement as HTMLElement);
          const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[event.key];
          if (to === undefined) return;
          event.preventDefault();
          all.at(to % all.length)?.focus();
        }}
      >
        {open ? children : null}
      </div>
    </>
  );
}
