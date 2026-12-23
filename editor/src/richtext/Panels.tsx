import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { NodeSelection, type Command, type EditorState } from 'prosemirror-state';
import {
  addColumnAfter, addColumnBefore, addRowAfter, addRowBefore, deleteColumn, deleteRow, deleteTable, mergeCells, splitCell,
} from 'prosemirror-tables';
import type { EditorView } from 'prosemirror-view';
import { Button, Input } from '../ui/controls';
import { embedOf } from '../canvas/embed';
import { embedUrl, fileKind, linkOf, mediaId } from './allow';
import { around, hasHeadingRow, insertEmbed, linkRange, removeAt, setAttrs, setLink, toggleHeadingRow, type Link } from './commands';
import { find, found, step, stopFinding } from './find';
import { Float, type Anchor } from './Float';
import { Icon } from './icons';
import { nounOf } from './views';
import { schema } from './schema';
import { choose, search, slash, type Block } from './slash';
import { Bar, Menu, Tool } from './Toolbar';

type Common = { view: EditorView; state: EditorState };
export type PickLink = () => Promise<{ href: string; label: string } | null>;

/** Where the selection is on the screen. */
export const atSelection = (view: EditorView): Anchor => () => {
  if (view.isDestroyed) return null;
  const { from, to } = view.state.selection;
  const a = view.coordsAtPos(from, 1);
  const b = view.coordsAtPos(to, -1);
  const [left, right] = a.top === b.top ? [a.left, b.right] : [Math.min(a.left, b.left), Math.max(a.right, b.right)];
  return new DOMRect(left, Math.min(a.top, b.top), right - left, Math.max(a.bottom, b.bottom) - Math.min(a.top, b.top));
};

const atNode = (view: EditorView, pos: number): Anchor => () => {
  const dom = view.isDestroyed ? null : view.nodeDOM(pos);
  return dom instanceof HTMLElement ? (dom.querySelector('.rt-media') ?? dom).getBoundingClientRect() : null;
};

/** Inside the upper edge of a picture, where it hides no text. */
const onPicture = (anchor: Anchor): Anchor => () => {
  const at = anchor();
  return at && at.height > 140 ? new DOMRect(at.left, at.top + 54, at.width, at.height - 54) : at;
};

/** Close when the pointer goes down anywhere else. */
function useAway(close: () => void) {
  const box = useRef<HTMLFormElement>(null);
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    const away = (e: Event) => {
      // A dialog opened from here is still part of it.
      if (!e.composedPath().includes(box.current!) && !(e.target as Element).closest?.('dialog.rt-picker')) latest.current();
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, []);
  return box;
}

/** What a person means by `example.com` or an email address. */
export function completeLink(value: string): string | null {
  const url = value.trim();
  if (/^[^\s@/:]+@[^\s@/:]+\.[^\s@/:]+$/.test(url)) return linkOf(`mailto:${url}`);
  if (/^[\p{L}\p{N}-]+(\.[\p{L}\p{N}-]+)+([/?#:].*)?$/u.test(url)) return linkOf(`https://${url}`);
  return linkOf(url);
}

export function LinkForm({ view, pos, pickLink, close }: { view: EditorView; pos: number | null; pickLink?: PickLink; close: () => void }) {
  // The picture at `pos` can be a link too.
  const figure = pos === null ? null : view.state.doc.nodeAt(pos);
  const range = linkRange(view.state);
  const [link] = useState<Link | null>(() => (figure ? (figure.attrs.href ? (figure.attrs as Link) : null) : range.link));
  const [href, setHref] = useState(link?.href ?? '');
  const [label, setLabel] = useState('');
  const [blank, setBlank] = useState(link?.target === '_blank');
  const [error, setError] = useState('');
  const needsLabel = !figure && !link && range.from === range.to;
  const id = useId();
  const box = useAway(close);
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  const apply = (value: Link | null, text = label) => {
    if (figure && pos !== null) {
      setAttrs(pos, { href: value?.href ?? null, target: value?.target ?? null, rel: value?.rel ?? null })(view.state, view.dispatch);
    } else setLink(value, text.trim())(view.state, view.dispatch);
    close();
    view.focus();
  };
  const make = (address: string): Link => ({ href: address, target: blank ? '_blank' : null, rel: blank ? 'noopener' : null });
  const submit = (e: Event) => {
    e.preventDefault();
    const address = completeLink(href);
    if (address) return apply(make(address));
    setError(href.trim() ? 'Use a web address, an email address, or a path such as /about.' : 'Enter an address.');
    input.current?.focus();
  };
  const pick = async () => {
    const page = await pickLink?.();
    if (page) apply(make(page.href), label || page.label);
    else input.current?.focus();
  };

  return (
    <Float at={pos === null ? atSelection(view) : atNode(view, pos)} side="bottom" align="start" class="rt-form">
      <form ref={box} aria-label={link ? 'Edit link' : 'Add a link'} onSubmit={submit}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.preventDefault();
          close();
          view.focus();
        }}>
        <label for={`${id}-href`}>Link to</label>
        <Input ref={input} id={`${id}-href`} value={href} placeholder="Paste or type an address" inputMode="url" autocomplete="off" spellcheck={false}
          aria-invalid={!!error} aria-describedby={error ? `${id}-error` : undefined}
          onInput={(e) => {
            setHref(e.currentTarget.value);
            setError('');
          }} />
        {error && <p id={`${id}-error`} role="alert">{error}</p>}
        {needsLabel && (
          <>
            <label for={`${id}-label`}>Text to show</label>
            <Input id={`${id}-label`} value={label} placeholder="The address, if left empty" onInput={(e) => setLabel(e.currentTarget.value)} />
          </>
        )}
        <label class="rt-option">
          <input type="checkbox" checked={blank} onChange={(e) => setBlank(e.currentTarget.checked)} /> Open in a new tab
        </label>
        <div class="rt-actions">
          {pickLink && <Button variant="ghost" onClick={pick}>Choose from this site…</Button>}
          {link && <Button variant="danger" onClick={() => apply(null)}>Remove link</Button>}
          <Button type="submit" variant="primary">{link ? 'Save' : 'Add link'}</Button>
        </div>
      </form>
    </Float>
  );
}

/** The address of the link the cursor is in. */
export function LinkCard({ view, state, edit }: Common & { edit: () => void }) {
  const { link, from, to } = linkRange(state);
  if (!link) return null;
  return (
    <Float side="bottom" class="rt-tools" at={() => {
      if (view.isDestroyed) return null;
      const a = view.coordsAtPos(from, 1);
      const b = view.coordsAtPos(to, -1);
      return new DOMRect(a.left, a.top, a.top === b.top ? b.right - a.left : 0, b.bottom - a.top);
    }}>
      <Bar label="Link" onEscape={() => view.focus()}>
        <a class="rt-address" href={link.href} target="_blank" rel="noopener noreferrer" title={`Open ${link.href}`}>
          {link.href.replace(/^(https?:\/\/(www\.)?|mailto:|tel:)/, '')}
        </a>
        <Tool label="Edit link" onClick={edit}>Edit</Tool>
        <Tool label="Remove link" onClick={() => {
          setLink(null)(view.state, view.dispatch);
          view.focus();
        }}>Remove</Tool>
      </Bar>
    </Float>
  );
}

export function EmbedForm({ view, close }: { view: EditorView; close: () => void }) {
  const [value, setValue] = useState('');
  const [error, setError] = useState('');
  const id = useId();
  const box = useAway(close);
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => input.current?.focus(), []);
  const kind = embedOf(value);
  const submit = (e: Event) => {
    e.preventDefault();
    const url = embedUrl(value);
    if (!url) {
      setError('Use the address of a YouTube or Vimeo video, a Google Maps embed, or a Calendly page.');
      input.current?.focus();
      return;
    }
    close();
    insertEmbed(url)(view.state, view.dispatch);
    view.focus();
  };
  return (
    <Float at={atSelection(view)} side="bottom" align="start" class="rt-form">
      <form ref={box} aria-label="Add an embed" onSubmit={submit}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.preventDefault();
          close();
          view.focus();
        }}>
        <label for={id}>Address of the video, map or calendar</label>
        <Input ref={input} id={id} value={value} placeholder="https://youtu.be/…" inputMode="url" autocomplete="off" spellcheck={false}
          aria-invalid={!!error} aria-describedby={`${id}-note`}
          onInput={(e) => {
            setValue(e.currentTarget.value);
            setError('');
          }} />
        <p id={`${id}-note`} role={error ? 'alert' : undefined} class={error ? undefined : 'rt-note'}>
          {error || (kind ? `${kind.title} found.` : 'Visitors load it from the provider when they open the page.')}
        </p>
        <div class="rt-actions"><Button type="submit" variant="primary">Add embed</Button></div>
      </form>
    </Float>
  );
}

const SIZE_NAMES = [
  { value: null, label: 'Original size' },
  { value: 'small', label: 'Small' },
  { value: 'medium', label: 'Medium' },
  { value: 'full', label: 'Full width' },
];

/** Tools for the selected picture, file or embed. */
export function FigureBar({ view, state, editLink, replace }: Common & { editLink: (pos: number) => void; replace: ((pos: number) => void) | null }) {
  const [writing, setWriting] = useState(false);
  const id = useId();
  const { selection } = state;
  const pos = selection.from;
  const node = selection instanceof NodeSelection ? selection.node : null;
  useEffect(() => setWriting(false), [pos, node?.attrs.src]);
  const field = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    if (writing) field.current?.focus();
  }, [writing]);
  if (!node) return null;
  const { attrs } = node;
  const picture = node.type === schema.nodes.figure;
  const file = node.type === schema.nodes.file;
  if (!(picture ? mediaId(attrs.src) : !file || fileKind(attrs.src.split(/[?#]/)[0]))) return null;
  const noun = picture ? 'image' : nounOf(node);
  const words = file ? 'name' : 'alt';
  const player = file && attrs.kind !== 'file' ? (view.nodeDOM(pos) as Element | null)?.querySelector<HTMLMediaElement>('video,audio') : null;
  const set = (values: Record<string, unknown>) => setAttrs(pos, values)(view.state, view.dispatch);
  const done = () => {
    setWriting(false);
    view.focus();
  };
  return (
    <Float at={picture || attrs.kind === 'video' ? onPicture(atNode(view, pos)) : atNode(view, pos)} class={writing ? 'rt-form' : 'rt-tools'}>
      {writing ? (
        <form aria-label={file ? 'Name' : 'Alt text'} onSubmit={(e) => {
          e.preventDefault();
          // A link without words could not be seen.
          set({ [words]: field.current?.value.trim() || (attrs.kind === 'file' ? attrs.name : '') });
          done();
        }} onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.preventDefault();
          done();
        }}>
          <label for={id}>{file ? 'Name' : 'Alt text'}</label>
          <Input ref={field} id={id} defaultValue={attrs[words]} maxLength={500} aria-describedby={`${id}-note`} />
          <p id={`${id}-note`} class="rt-note">
            {file ? (player ? `Read out to people who cannot see the ${noun}.` : 'Visitors read this on the link, and save the file under this name.')
              : 'Say what the picture shows, for people who cannot see it. Leave it empty if it is only decoration.'}
          </p>
          <div class="rt-actions">
            <Button variant="ghost" onClick={done}>Cancel</Button>
            <Button type="submit" variant="primary">Save</Button>
          </div>
        </form>
      ) : (
        <Bar label={noun[0].toUpperCase() + noun.slice(1)} onEscape={() => view.focus()}>
          {player && <Tool label={`Play or pause the ${noun}`} onClick={() => void (player.paused ? player.play().catch(() => {}) : player.pause())}>Play</Tool>}
          {(!file || attrs.kind === 'video') && <Menu label="Size" text={SIZE_NAMES.find((s) => s.value === attrs.size)?.label ?? 'Original size'} one onClose={() => view.focus()}
            items={SIZE_NAMES.map((s) => ({ id: s.label, label: s.label, checked: s.value === attrs.size, run: () => set({ size: s.value }) }))} />}
          {picture && <Tool label={attrs.alt ? `Alt text: ${attrs.alt}` : 'No alt text yet'} class={attrs.alt ? '' : 'is-missing'} onClick={() => setWriting(true)}>Alt text</Tool>}
          {file && <Tool label={attrs.name ? `Name: ${attrs.name}` : 'No name yet'} class={attrs.name ? '' : 'is-missing'} onClick={() => setWriting(true)}>Name</Tool>}
          {picture && <Tool label="Link" icon="link" pressed={!!attrs.href} onClick={() => editLink(pos)} />}
          {(picture || file) && replace && <Tool label={`Replace ${noun}`} onClick={() => replace(pos)}>Replace</Tool>}
          <Tool label={`Remove ${noun}`} icon="trash" onClick={() => {
            removeAt(pos)(view.state, view.dispatch);
            view.focus();
          }} />
        </Bar>
      )}
    </Float>
  );
}

/** Tools for the table around the cursor. */
export function TableBar({ view, state }: Common) {
  const table = around(state, (node) => node.type === schema.nodes.table);
  if (!table) return null;
  const run = (command: Command) => {
    command(view.state, view.dispatch, view);
    view.focus();
  };
  const item = (id: string, label: string, command: Command, danger = false) => ({ id, label, danger, disabled: !command(state), run: () => run(command) });
  return (
    <Float at={atNode(view, table.pos)} side="bottom" class="rt-tools" align="start">
      <Bar label="Table" onEscape={() => view.focus()}>
        <Tool label="Add a row below" onClick={() => run(addRowAfter)}><Icon name="plus" />Row</Tool>
        <Tool label="Add a column after" onClick={() => run(addColumnAfter)}><Icon name="plus" />Column</Tool>
        <Tool label="First row is a heading" pressed={hasHeadingRow(table.node)} onClick={() => run(toggleHeadingRow)}>Heading row</Tool>
        <Menu label="More table tools" icon="more" onClose={() => view.focus()} items={[
          item('row-above', 'Add a row above', addRowBefore),
          item('column-before', 'Add a column before', addColumnBefore),
          item('merge', 'Merge selected cells', mergeCells),
          item('split', 'Split cell', splitCell),
          item('row', 'Remove row', deleteRow, true),
          item('column', 'Remove column', deleteColumn, true),
          item('table', 'Remove table', deleteTable, true),
        ]} />
      </Bar>
    </Float>
  );
}

export function FindBar({ view, state, close }: Common & { close: () => void }) {
  const { query, hits, at } = found(state);
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    const { from, to } = view.state.selection;
    const chosen = view.state.doc.textBetween(from, to, ' ');
    if (chosen && chosen.length < 80) find(view, chosen);
    if (input.current) input.current.value = chosen.length < 80 ? chosen : '';
    input.current?.focus();
    input.current?.select();
  }, []);
  return (
    <div class="rt-find" role="search" aria-label="Find in text" onKeyDown={(e) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      close();
    }}>
      <Input ref={input} type="text" aria-label="Find in text" placeholder="Find in text" autocomplete="off" enterKeyHint="search"
        onInput={(e) => find(view, e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key !== 'Enter') return;
          e.preventDefault();
          step(view, e.shiftKey ? -1 : 1);
        }} />
      <output aria-live="polite">{query.trim() ? (hits.length ? `${at + 1} of ${hits.length}` : 'Not found') : ''}</output>
      <Tool label="Previous match" icon="up" disabled={!hits.length} onClick={() => step(view, -1)} />
      <Tool label="Next match" icon="down" disabled={!hits.length} onClick={() => step(view, 1)} />
      <Tool label="Close find" icon="close" onClick={close} />
    </div>
  );
}

export const closeFind = (view: EditorView) => {
  stopFinding(view);
  view.focus();
};

export function SlashMenu({ view, state, id, blocks }: Common & { id: string; blocks: Block[] }) {
  const open = slash(state);
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => list.current?.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' }), [open?.at, open?.query]);
  if (!open) return null;
  const hits = search(blocks, open.query);
  return (
    <Float side="bottom" align="start" class="rt-menu rt-slash" at={() => {
      if (view.isDestroyed) return null;
      const { left, top, bottom } = view.coordsAtPos(Math.min(open.from, view.state.doc.content.size));
      return new DOMRect(left, top, 0, bottom - top);
    }}>
      {hits.length ? (
        <div ref={list} id={id} role="listbox" aria-label="Blocks" onMouseDown={(e) => e.preventDefault()}>
          {hits.map((block, i) => (
            <div key={block.id} id={`${id}-${block.id}`} role="option" aria-selected={i === open.at} onClick={() => choose(view, block)}>
              <Icon name={block.icon} />
              <span>{block.title}<small>{block.hint}</small></span>
            </div>
          ))}
        </div>
      ) : (
        <p class="rt-note" role="status">No block called “{open.query}”</p>
      )}
    </Float>
  );
}
