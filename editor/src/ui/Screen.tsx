import { createContext, type ComponentChildren } from 'preact';
import { useContext, useLayoutEffect } from 'preact/hooks';

/** What the workspace knows of the screen it opens: how it is called, and the rows of tabs of its section. */
export const Around = createContext<{ title: string; tabs?: ComponentChildren }>({ title: '' });

/** Something that leads back: an address, or what to do. */
export interface Back {
  label: string;
  href?: string;
  onClick: (event: MouseEvent) => void;
}

/**
 * Every screen of the workspace: the title, always at the same place, the tabs of its section under it,
 * and the rest. There are two widths, the whole one and the one of a form.
 */
export function Screen({ title, back, actions, about, form, class: extra = '', children }: {
  /** Only where it is not the one of the menu. */
  title?: string;
  back?: Back;
  /** Buttons at the end of the line of the title. The most important one comes last. */
  actions?: ComponentChildren;
  /** One or two sentences about the screen. */
  about?: ComponentChildren;
  form?: boolean;
  class?: string;
  children?: ComponentChildren;
}) {
  const around = useContext(Around);
  return (
    <section class={`screen${form ? ' screen--form' : ''}${extra && ' ' + extra}`}>
      {back && (back.href
        ? <a class="screen-back" href={back.href} onClick={back.onClick}><span aria-hidden="true">‹</span> {back.label}</a>
        : <button type="button" class="screen-back" onClick={back.onClick}><span aria-hidden="true">‹</span> {back.label}</button>)}
      <header class="screen-head">
        <h1 class="screen-title">{title ?? around.title}</h1>
        {actions && <div class="screen-actions">{actions}</div>}
      </header>
      {around.tabs}
      <div class="screen-body">
        {about && <p class="screen-about">{about}</p>}
        {children}
      </div>
    </section>
  );
}

/** Moves the open one of a row that is wider than the window into sight, and says on which side there is more. */
export function useRowInSight(row: { current: HTMLElement | null }, open: string) {
  useLayoutEffect(() => {
    const box = row.current;
    if (!box) return;
    const at = box.querySelector<HTMLElement>('[aria-current], [aria-selected=true], [aria-pressed=true]');
    if (at) box.scrollLeft = at.offsetLeft - box.offsetLeft - (box.clientWidth - at.offsetWidth) / 2;
    const look = () => {
      box.toggleAttribute('data-before', box.scrollLeft > 1);
      box.toggleAttribute('data-after', box.scrollLeft + box.clientWidth < box.scrollWidth - 1);
    };
    look();
    const wide = new ResizeObserver(look);
    wide.observe(box);
    box.addEventListener('scroll', look, { passive: true });
    return () => {
      wide.disconnect();
      box.removeEventListener('scroll', look);
    };
  }, [open]);
}
