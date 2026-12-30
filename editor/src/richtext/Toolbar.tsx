import type { ComponentChildren, RefObject } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { setBlockType, toggleMark } from 'prosemirror-commands';
import { redo, redoDepth, undo, undoDepth } from 'prosemirror-history';
import type { MarkType } from 'prosemirror-model';
import type { Command, EditorState } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { blockKind, markActive, setBlock, toggleList, toggleQuote, type BlockKind } from './commands';
import { Float } from './Float';
import { Icon } from './icons';
import { schema } from './schema';
import type { Block } from './slash';
import { t } from '../words';

const { nodes: n, marks: m } = schema;
const MAC = /Mac|iP(hone|ad|od)/.test(globalThis.navigator?.platform ?? '');

/** Keys as they are written on the reader's keyboard. */
export function keysLabel(shortcut: string): string {
  const keys = shortcut.replace(/[a-z]$/, (letter) => letter.toUpperCase());
  if (!MAC) return keys.replace(t('richtext.Toolbar.mod'), t('richtext.Toolbar.ctrl')).replaceAll('-', '+');
  return keys.replace(t('richtext.Toolbar.mod'), '⌘').replace(t('richtext.Toolbar.shift'), '⇧').replace(t('richtext.Toolbar.alt'), '⌥').replaceAll('-', '');
}

const items = (el: HTMLElement) =>
  [...el.querySelectorAll<HTMLElement>('button, select, input, a[href]')].filter(
    (b) => !(b as HTMLButtonElement).disabled && b.closest('[popover]') === el.closest('[popover]') && getComputedStyle(b).display !== 'none',
  );

/** Looks at something, and gives back what is to be changed. */
type Look = () => (() => void) | false | undefined;
let looks = new Set<Look>();
/**
 * A page being translated has hundreds of these rows. To look at one after a change to another
 * makes the browser work out the whole screen again, so all are looked at before one is changed.
 */
function together(look: Look) {
  if (!looks.size)
    queueMicrotask(() => {
      const all = looks;
      looks = new Set();
      for (const change of [...all].map((one) => one())) if (change) change();
    });
  looks.add(look);
  return () => void looks.delete(look);
}

/** A row of controls with one tab stop. Arrow keys move along it. */
export function Bar({ label, class: className = '', onEscape, at, children }: { label: string; class?: string; onEscape: () => void; at?: RefObject<HTMLDivElement | null>; children: ComponentChildren }) {
  const own = useRef<HTMLDivElement>(null);
  const bar = at ?? own;
  const stop = useRef<HTMLElement | null>(null);
  // Buttons come, go and get disabled, so the one stop is chosen after every drawing.
  useLayoutEffect(() => together(() => {
    const all = items(bar.current!);
    return () => {
      if (!stop.current || !all.includes(stop.current)) stop.current = all[0] ?? null;
      for (const el of all) el.tabIndex = el === stop.current ? 0 : -1;
    };
  }));
  const keydown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      onEscape();
      return;
    }
    const all = items(bar.current!);
    const at = all.indexOf(e.target as HTMLElement);
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (at < 0 || to === undefined) return;
    e.preventDefault();
    all[(to + all.length) % all.length]?.focus();
  };
  const focus = (e: FocusEvent) => {
    const all = items(bar.current!);
    if (!all.includes(e.target as HTMLElement)) return;
    stop.current = e.target as HTMLElement;
    for (const el of all) el.tabIndex = el === stop.current ? 0 : -1;
  };
  return (
    <div ref={bar} role="toolbar" aria-label={label} class={`rt-bar ${className}`} onKeyDown={keydown} onFocusCapture={focus}
      // The text keeps its selection when a button is pressed.
      onMouseDown={(e) => !(e.target as HTMLElement).closest('input, select') && e.preventDefault()}>
      {children}
    </div>
  );
}

type ToolProps = {
  label: string;
  icon?: string;
  keys?: string;
  pressed?: boolean;
  disabled?: boolean;
  class?: string;
  onClick: () => void;
  children?: ComponentChildren;
};

export function Tool({ label, icon, keys, pressed, disabled, class: className = '', onClick, children }: ToolProps) {
  return (
    <button type="button" class={`rt-tool ${className}`} aria-label={children ? undefined : label} aria-pressed={pressed}
      aria-keyshortcuts={keys?.replace(t('richtext.Toolbar.mod'), MAC ? t('richtext.Toolbar.meta') : t('richtext.Toolbar.control')).replaceAll('-', '+')}
      title={keys ? `${label} (${keysLabel(keys)})` : label} disabled={disabled} onClick={onClick}>
      {icon && <Icon name={icon} />}
      {children}
    </button>
  );
}

export type MenuItem = { id: string; label: string; hint?: string; icon?: string; keys?: string; checked?: boolean; disabled?: boolean; danger?: boolean; run: () => void };

/** A button that opens a list of choices. With `one`, they exclude each other. */
export function Menu({ label, icon, text, items: choices, one = false, onClose }: { label: string; icon?: string; text?: string; items: MenuItem[]; one?: boolean; onClose: () => void }) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const options = () => [...(list.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not(:disabled)') ?? [])];
  useLayoutEffect(() => {
    if (!open) return;
    (options().find((o) => o.ariaChecked === 'true') ?? options()[0])?.focus();
    const away = (e: Event) => {
      // On the canvas the tools are in a shadow root, which the target of an event does not show.
      const path = e.composedPath();
      if (!path.includes(list.current!) && !path.includes(button.current!)) setOpen(false);
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const keydown = (e: KeyboardEvent) => {
    const all = options();
    const at = all.indexOf((list.current!.getRootNode() as Document | ShadowRoot).activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (to !== undefined) all[(to + all.length) % all.length]?.focus();
    else if (e.key === 'Escape' || e.key === 'Tab') {
      setOpen(false);
      button.current?.focus();
    } else if (/^\S$/.test(e.key) && !e.metaKey && !e.ctrlKey) {
      const letter = e.key.toLowerCase();
      [...all.slice(at + 1), ...all.slice(0, at + 1)].find((o) => o.textContent?.trim().toLowerCase().startsWith(letter))?.focus();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const choose = (item: MenuItem) => {
    setOpen(false);
    onClose();
    item.run();
  };
  return (
    <>
      <button ref={button} type="button" class={`rt-tool${text ? ' rt-tool--menu' : ''}`} aria-label={text ? `${label}: ${text}` : label} title={label}
        aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}
        onKeyDown={(e) => {
          if (e.key !== 'ArrowDown') return;
          e.preventDefault();
          setOpen(true);
        }}>
        {icon && <Icon name={icon} />}
        {text && <span>{text}</span>}
        {text && <Icon name="down" />}
      </button>
      {open && (
        <Float at={() => button.current?.getBoundingClientRect()} side="bottom" align="start" class="rt-menu">
          <div ref={list} role="menu" aria-label={label} onKeyDown={keydown}>
            {choices.map((item) => (
              <button type="button" key={item.id} role={item.checked === undefined ? 'menuitem' : one ? 'menuitemradio' : 'menuitemcheckbox'} aria-checked={item.checked}
                class={item.danger ? 'is-danger' : undefined} tabIndex={-1} disabled={item.disabled} onClick={() => choose(item)}>
                {item.icon && <Icon name={item.icon} />}
                <span>{item.label}{item.hint && <small>{item.hint}</small>}</span>
                {item.keys && <kbd>{keysLabel(item.keys)}</kbd>}
              </button>
            ))}
          </div>
        </Float>
      )}
    </>
  );
}

const STYLES: { kind: BlockKind; label: string; icon: string; keys?: string; command: Command }[] = [
  { kind: 'text', label: t('richtext.Toolbar.text'), icon: 'text', keys: 'Mod-Alt-0', command: setBlock(n.paragraph) },
  { kind: 'h2', label: t('richtext.Toolbar.heading'), icon: 'H2', keys: 'Mod-Alt-2', command: setBlockType(n.heading, { level: 2 }) },
  { kind: 'h3', label: t('richtext.Toolbar.subheading'), icon: 'H3', keys: 'Mod-Alt-3', command: setBlockType(n.heading, { level: 3 }) },
  { kind: 'h4', label: t('richtext.Toolbar.small_heading'), icon: 'H4', keys: 'Mod-Alt-4', command: setBlockType(n.heading, { level: 4 }) },
  { kind: 'quote', label: t('richtext.Toolbar.quote'), icon: 'quote', keys: 'Mod-Shift-b', command: toggleQuote() },
  { kind: 'code', label: t('richtext.Toolbar.code_block'), icon: 'codeblock', keys: 'Mod-Alt-c', command: setBlockType(n.code_block) },
];
const LISTS = { bullets: t('richtext.Toolbar.bulleted_list'), numbers: t('richtext.Toolbar.numbered_list'), tasks: t('richtext.Toolbar.task_list') } as const;

/** A tool, as a button or in the list behind the three dots. */
type Entry = { id: string; label: string; icon: string; keys?: string; pressed?: boolean; disabled?: boolean; run: () => void };
/** What keeps its button longest when the row is narrow. */
const FIRST = ['strong', 'em', 'link', 'bullets', 'undo', 'redo', 'ai', 'numbers', 'expand', 'tasks', 'find', 'underline', 'strike', 'highlight', 'code'];
const EXTRA = ['underline', 'strike', 'highlight', 'code'];

const widths = new Map<Element, (width: number) => void>();
let watch: ResizeObserver | undefined;
/** One for all rows: with one for each, every row is drawn before the next one hears of its width. */
function watchWidth(bar: Element, tell: (width: number) => void) {
  watch ??= new ResizeObserver((all) => all.forEach(({ target, contentRect }) => widths.get(target)?.(Math.round(contentRect.width))));
  widths.set(bar, tell);
  watch.observe(bar);
  return () => {
    watch!.unobserve(bar);
    widths.delete(bar);
    if (!widths.size) watch = undefined;
  };
}

/** How many tools have room in the row. It is measured, because their names and the width of the panel differ. */
function useRoom(total: number, style: string, off: boolean) {
  const bar = useRef<HTMLDivElement>(null);
  const [width, measure] = useState(0);
  const key = `${width} ${style} ${total}`;
  const [found, set] = useState({ key, count: total });
  const count = found.key === key ? found.count : total;
  useLayoutEffect(() => {
    if (!off && globalThis.ResizeObserver) return watchWidth(bar.current!, measure);
  }, [off]);
  useLayoutEffect(() => {
    if (off || !count) return;
    return together(() => {
      const over = bar.current!.scrollWidth - bar.current!.clientWidth;
      // No tool takes 45 pixels, so none goes that had room.
      return over > 0 && (() => set({ key, count: Math.max(0, count - Math.max(1, Math.floor(over / 45))) }));
    });
  }, [key, count]);
  return { bar, count };
}

type Props = {
  view: EditorView;
  state: EditorState;
  /** Beside the selection there is room for the formatting of text only. */
  floating?: boolean;
  blocks: Block[];
  onLink: () => void;
  /** Ask the AI about this text. Only for whoever has set one up. */
  onAi?: () => void;
  /** Undo that is not only about this text. */
  onUndo?: (redo: boolean) => void;
  onFind?: () => void;
  onExpand?: () => void;
};

export function Toolbar({ view, state, floating = false, blocks, onLink, onAi, onUndo, onFind, onExpand }: Props) {
  const run = (command: Command) => {
    command(view.state, view.dispatch, view);
    view.focus();
  };
  const mark = (type: MarkType, label: string, icon: string, keys: string): Entry => ({
    id: type.name, label, icon, keys, pressed: markActive(state, type), disabled: !toggleMark(type)(state), run: () => run(toggleMark(type)),
  });
  const kind = blockKind(state);
  const clear: Command = (now, dispatch) => {
    const { from, to } = now.selection;
    dispatch?.(now.tr.removeMark(from, to).setStoredMarks([]));
    return true;
  };
  const marks: Entry[] = [
    mark(m.strong, t('richtext.Toolbar.bold'), 'bold', 'Mod-b'),
    mark(m.em, t('richtext.Toolbar.italic'), 'italic', 'Mod-i'),
    mark(m.underline, t('richtext.Toolbar.underline'), 'underline', 'Mod-u'),
    mark(m.strike, t('richtext.Toolbar.strikethrough'), 'strike', 'Mod-Shift-x'),
    mark(m.highlight, t('richtext.Toolbar.highlight'), 'highlight', 'Mod-Shift-h'),
    mark(m.code, t('richtext.Toolbar.inline_code'), 'code', 'Mod-e'),
    { id: 'link', label: t('richtext.Toolbar.link'), icon: 'link', keys: 'Mod-k', pressed: markActive(state, m.link), disabled: !toggleMark(m.link, { href: '#' })(state) && state.selection.$from.parent.type.spec.code === true, run: onLink },
    ...(onAi ? [{ id: 'ai', label: t('richtext.Toolbar.ai'), icon: 'ai', run: onAi }] : []),
  ];
  const lists: Entry[] = floating ? [] : (Object.keys(LISTS) as (keyof typeof LISTS)[]).map((list) => ({
    id: list, label: LISTS[list], icon: list, pressed: kind === list, disabled: !toggleList(list)(state),
    keys: { numbers: 'Mod-Shift-7', bullets: 'Mod-Shift-8', tasks: 'Mod-Shift-9' }[list], run: () => run(toggleList(list)),
  }));
  const rest: Entry[] = floating ? [] : [
    { id: 'undo', label: t('richtext.Toolbar.undo'), icon: 'undo', keys: 'Mod-z', disabled: !onUndo && !undoDepth(state), run: () => (onUndo ? onUndo(false) : run(undo)) },
    { id: 'redo', label: t('richtext.Toolbar.redo'), icon: 'redo', keys: 'Mod-Shift-z', disabled: !onUndo && !redoDepth(state), run: () => (onUndo ? onUndo(true) : run(redo)) },
    ...(onFind ? [{ id: 'find', label: t('richtext.Toolbar.find_in_text'), icon: 'find', keys: 'Mod-f', run: onFind }] : []),
    ...(onExpand ? [{ id: 'expand', label: t('richtext.Toolbar.write_in_full_screen'), icon: 'expand', keys: 'Mod-Shift-f', run: onExpand }] : []),
  ];
  const all = [...marks, ...lists, ...rest];
  const style = STYLES.find((s) => s.kind === kind)?.label ?? LISTS[kind as keyof typeof LISTS] ?? t('richtext.Toolbar.style');
  const { bar, count } = useRoom(all.length, style, floating);
  // Beside the selection the style sheet leaves these out on a phone.
  const folded = floating ? new Set(all.filter(({ id }) => EXTRA.includes(id)))
    : new Set([...all].sort((a, b) => FIRST.indexOf(a.id) - FIRST.indexOf(b.id)).slice(count));
  const show = (some: Entry[]) => some.filter((one) => floating || !folded.has(one)).map(({ run, ...one }) =>
    <Tool key={one.id} {...one} class={floating && folded.has(all.find(({ id }) => id === one.id)!) ? 'rt-extra' : ''} onClick={run} />);
  const inMenu = (one: Entry): MenuItem => ({ ...one, icon: undefined, checked: one.pressed });
  return (
    <Bar label={t('richtext.Toolbar.formatting')} onEscape={() => view.focus()} at={bar}>
      <Menu label={t('richtext.Toolbar.style')} text={style} one onClose={() => view.focus()}
        items={STYLES.map((s) => ({ id: s.kind, label: s.label, icon: s.icon, keys: s.keys, checked: s.kind === kind, disabled: s.kind !== kind && !s.command(state), run: () => s.kind !== kind && run(s.command) }))} />
      <span class="rt-group">
        {show(marks)}
        <Menu label={floating ? t('richtext.Toolbar.more_formatting') : t('richtext.Toolbar.more_tools')} icon="more" onClose={() => view.focus()} items={[
          ...all.filter((one) => folded.has(one)).map(inMenu),
          inMenu(mark(m.sup, t('richtext.Toolbar.superscript'), '', 'Mod-.')),
          inMenu(mark(m.sub, t('richtext.Toolbar.subscript'), '', 'Mod-,')),
          { id: 'clear', label: t('richtext.Toolbar.clear_formatting'), disabled: state.selection.empty, run: () => run(clear) },
        ]} />
      </span>
      {!floating && (
        <>
          <span class="rt-group">
            {show(lists)}
            <Menu label={t('richtext.Toolbar.add_a_block')} icon="plus" onClose={() => view.focus()}
              items={blocks.filter((b) => !['text', 'h2', 'h3', 'h4', 'bullets', 'numbers', 'tasks'].includes(b.id)).map((b) => ({ id: b.id, label: b.title, hint: b.hint, icon: b.icon, run: () => b.run(view) }))} />
          </span>
          <span class="rt-group rt-group--end">{show(rest)}</span>
        </>
      )}
    </Bar>
  );
}
