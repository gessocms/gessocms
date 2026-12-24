import type { ComponentChildren } from 'preact';
import { useId, useRef } from 'preact/hooks';
import { useRowInSight } from './Screen';
import './kit.css';

/** A control with its name, a word of help, and what is wrong with it. `children` gets what connects them. */
export function Field({ label, help, error, children }: {
  label: string;
  help?: string;
  error?: string;
  children: (props: { id: string; 'aria-describedby'?: string; 'aria-invalid'?: true }) => ComponentChildren;
}) {
  const id = useId();
  const said = [help && id + '-help', error && id + '-error'].filter(Boolean).join(' ');
  return (
    <div class="g-field">
      <label for={id}>{label}</label>
      {children({ id, 'aria-describedby': said || undefined, 'aria-invalid': error ? true : undefined })}
      {help && <small id={id + '-help'}>{help}</small>}
      {error && <span id={id + '-error'} class="field-error">{error}</span>}
    </div>
  );
}

export interface Tab<T extends string> {
  id: T;
  label: string;
}

/** A few views of one thing. Arrow keys move between them; only the open one is drawn. */
export function TabList<T extends string>({ label, tabs, open, onOpen, children }: {
  label: string;
  tabs: readonly Tab<T>[];
  open: T;
  onOpen: (id: T) => void;
  children?: ComponentChildren;
}) {
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  useRowInSight(list, open);
  return (
    <div class="g-tabs">
      <div ref={list} role="tablist" aria-label={label} onKeyDown={(event) => {
        const at = tabs.findIndex((tab) => tab.id === open);
        const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: -1 }[event.key];
        if (to === undefined) return;
        event.preventDefault();
        const next = tabs.at(to % tabs.length)!.id;
        onOpen(next);
        list.current?.querySelector<HTMLElement>(`[data-tab="${CSS.escape(next)}"]`)?.focus();
      }}>
        {tabs.map((tab) => (
          <button key={tab.id} type="button" role="tab" id={`${id}-${tab.id}`} data-tab={tab.id} aria-selected={tab.id === open}
            aria-controls={id} tabIndex={tab.id === open ? 0 : -1} onClick={() => onOpen(tab.id)}>
            {tab.label}
          </button>
        ))}
      </div>
      <div id={id} role="tabpanel" aria-labelledby={`${id}-${open}`} tabIndex={0}>{children}</div>
    </div>
  );
}

/** Nothing is here yet: what will be, and the one thing to do about it. */
export function Empty({ title, children, action }: { title: string; children?: ComponentChildren; action?: ComponentChildren }) {
  return (
    <div class="g-empty">
      <h2>{title}</h2>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

/** Lines in the place of what is still loading. `label` is what a screen reader says. */
export function Skeleton({ label, lines, rows }: {
  label: string;
  lines?: number;
  /** Shaped like the rows of a list. */
  rows?: boolean;
}) {
  lines ??= rows ? 6 : 3;
  return (
    <div class={rows ? 'g-skeleton g-skeleton--rows' : 'g-skeleton'} role="status">
      <span class="sr-only">{label}</span>
      {Array.from({ length: lines }, (_, line) => <i key={line} aria-hidden="true" />)}
    </div>
  );
}

export type Tone = 'plain' | 'good' | 'warn' | 'bad' | 'plan';

/** Where something stands, in words and with a colour. */
export function Badge({ tone = 'plain', children }: { tone?: Tone; children: ComponentChildren }) {
  return <span class="g-badge" data-tone={tone}>{children}</span>;
}

export function Card({ children, class: extra = '' }: { children: ComponentChildren; class?: string }) {
  return <section class={`g-card ${extra}`}>{children}</section>;
}
