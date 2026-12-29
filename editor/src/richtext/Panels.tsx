import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { NodeSelection, type Command, type EditorState } from 'prosemirror-state';
import {
  addColumnAfter, addColumnBefore, addRowAfter, addRowBefore, deleteColumn, deleteRow, deleteTable, mergeCells, splitCell,
} from 'prosemirror-tables';
import type { EditorView } from 'prosemirror-view';
import { Button, Input } from '../ui/controls';
import { embedOf } from '../canvas/embed';
import { completeLink, embedUrl, fileKind, mediaId } from './allow';
import { around, galleryAt, hasHeadingRow, insertButton, insertEmbed, linkRange, moveBlock, removeAt, setAttrs, setLink, toggleHeadingRow, type Link } from './commands';
import { find, found, step, stopFinding } from './find';
import { Float, type Anchor } from './Float';
import { Icon } from './icons';
import { nounOf } from './views';
import { schema } from './schema';
import { choose, search, slash, type Block } from './slash';
import { Bar, Menu, Tool } from './Toolbar';
import { t } from '../words';

type Common = { view: EditorView; state: EditorState };
/** Choose something of this site, starting with a search for `words`. */
export type PickLink = (words?: string) => Promise<{ href: string; label: string } | null>;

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

/** The picture at `pos` of a gallery with its caption: the tools are under both, for they are wider than the picture. */
const atPictureInRow = (view: EditorView, pos: number): Anchor => () => {
  const dom = view.isDestroyed ? null : view.nodeDOM(pos);
  return dom instanceof HTMLElement ? dom.getBoundingClientRect() : null;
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

/** With `button`, what is written becomes one, with a text of its own. */
export function LinkForm({ view, pos, pickLink, close, button = false }: { view: EditorView; pos: number | null; pickLink?: PickLink; close: () => void; button?: boolean }) {
  // The picture or button at `pos` leads somewhere as a whole.
  const figure = pos === null ? null : view.state.doc.nodeAt(pos);
  const range = linkRange(view.state);
  const [link] = useState<Link | null>(() => (figure ? (figure.attrs.href ? (figure.attrs as Link) : null) : button ? null : range.link));
  const [href, setHref] = useState(link?.href ?? '');
  const [label, setLabel] = useState('');
  const [blank, setBlank] = useState(link?.target === '_blank');
  const [error, setError] = useState('');
  const needsLabel = button || !figure && !link && range.from === range.to;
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
    } else if (button && value) insertButton(value, text.trim() || t('richtext.Panels.read_more'))(view.state, view.dispatch);
    else setLink(value, text.trim())(view.state, view.dispatch);
    close();
    view.focus();
  };
  const make = (address: string): Link => ({ href: address, target: blank ? '_blank' : null, rel: blank ? 'noopener' : null });
  const address = completeLink(href);
  // Words are not an address: they look for a page.
  const words = !address && pickLink && !/^[a-z][\w+.-]*:/i.test(href.trim()) ? href.trim() : '';
  const submit = (e: Event) => {
    e.preventDefault();
    if (address) return apply(make(address));
    if (words) return void pick(words);
    setError(href.trim() ? t('richtext.Panels.use_a_web_address_an') : t('richtext.Panels.enter_an_address'));
    input.current?.focus();
  };
  const pick = async (words?: string) => {
    const page = await pickLink?.(words);
    if (page) apply(make(page.href), label || page.label);
    else input.current?.focus();
  };

  return (
    <Float at={pos === null ? atSelection(view) : atNode(view, pos)} side="bottom" align="start" class="rt-form">
      <form ref={box} aria-label={button ? t('richtext.Panels.add_a_button') : link ? t('richtext.Panels.edit_link') : t('richtext.Panels.add_a_link')} onSubmit={submit}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.preventDefault();
          close();
          view.focus();
        }}>
        <label for={`${id}-href`}>{t('richtext.Panels.link_to')}</label>
        <Input ref={input} id={`${id}-href`} value={href} placeholder={pickLink ? t('richtext.Panels.type_an_address_or_search') : t('richtext.Panels.paste_or_type_an_address')} inputMode="url" autocomplete="off" spellcheck={false}
          aria-invalid={!!error} aria-describedby={error ? `${id}-error` : undefined}
          onInput={(e) => {
            setHref(e.currentTarget.value);
            setError('');
          }} />
        {error && <p id={`${id}-error`} role="alert">{error}</p>}
        {needsLabel && (
          <>
            <label for={`${id}-label`}>{t('richtext.Panels.text_to_show')}</label>
            <Input id={`${id}-label`} value={label} placeholder={button ? t('richtext.Panels.read_more') : t('richtext.Panels.the_address_if_left_empty')} onInput={(e) => setLabel(e.currentTarget.value)} />
          </>
        )}
        <label class="rt-option">
          <input type="checkbox" checked={blank} onChange={(e) => setBlank(e.currentTarget.checked)} /> {t('richtext.Panels.open_in_a_new_tab')}
        </label>
        <div class="rt-actions">
          {pickLink && <Button variant="ghost" onClick={() => pick()}>{t('richtext.Panels.choose_from_this_site')}</Button>}
          {link && figure?.type !== schema.nodes.button && <Button variant="danger" onClick={() => apply(null)}>{t('richtext.Panels.remove_link')}</Button>}
          <Button type="submit" variant="primary">{words ? t('richtext.Panels.search_this_site') : link ? t('richtext.Panels.save') : button ? t('richtext.Panels.add_button') : t('richtext.Panels.add_link')}</Button>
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
      <Bar label={t('richtext.Panels.link')} onEscape={() => view.focus()}>
        <a class="rt-address" href={link.href} target="_blank" rel="noopener noreferrer" title={t('richtext.Panels.open', { href: link.href })}>
          {link.href.replace(/^(https?:\/\/(www\.)?|mailto:|tel:)/, '')}
        </a>
        <Tool label={t('richtext.Panels.edit_link')} onClick={edit}>{t('richtext.Panels.edit')}</Tool>
        <Tool label={t('richtext.Panels.remove_link')} onClick={() => {
          setLink(null)(view.state, view.dispatch);
          view.focus();
        }}>{t('richtext.Panels.remove')}</Tool>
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
      setError(t('richtext.Panels.use_the_address_of_a'));
      input.current?.focus();
      return;
    }
    close();
    insertEmbed(url)(view.state, view.dispatch);
    view.focus();
  };
  return (
    <Float at={atSelection(view)} side="bottom" align="start" class="rt-form">
      <form ref={box} aria-label={t('richtext.Panels.add_an_embed')} onSubmit={submit}
        onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.preventDefault();
          close();
          view.focus();
        }}>
        <label for={id}>{t('richtext.Panels.address_of_the_video_map')}</label>
        <Input ref={input} id={id} value={value} placeholder="https://youtu.be/…" inputMode="url" autocomplete="off" spellcheck={false}
          aria-invalid={!!error} aria-describedby={`${id}-note`}
          onInput={(e) => {
            setValue(e.currentTarget.value);
            setError('');
          }} />
        <p id={`${id}-note`} role={error ? 'alert' : undefined} class={error ? undefined : 'rt-note'}>
          {error || (kind ? t('richtext.Panels.found', { title: kind.title }) : t('richtext.Panels.visitors_load_it_from_the'))}
        </p>
        <div class="rt-actions"><Button type="submit" variant="primary">{t('richtext.Panels.add_embed')}</Button></div>
      </form>
    </Float>
  );
}

const SIZE_NAMES = [
  { value: null, label: t('richtext.Panels.original_size') },
  { value: 'small', label: t('richtext.Panels.small') },
  { value: 'medium', label: t('richtext.Panels.medium') },
  { value: 'full', label: t('richtext.Panels.full_width') },
];

/** Tools for the selected picture, file or embed. */
export function FigureBar({ view, state, editLink, replace, pictures }: Common & { editLink: (pos: number) => void; replace: ((pos: number) => void) | null; pictures: (() => void) | null }) {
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
  const gallery = galleryAt(state);
  const run = (command: Command) => {
    command(view.state, view.dispatch, view);
    view.focus();
  };
  const file = node.type === schema.nodes.file;
  if (!(picture ? mediaId(attrs.src) : !file || fileKind(attrs.src.split(/[?#]/)[0]))) return null;
  const noun = picture ? t('richtext.Panels.image') : nounOf(node);
  const words = file ? 'name' : 'alt';
  const player = file && attrs.kind !== 'file' ? (view.nodeDOM(pos) as Element | null)?.querySelector<HTMLMediaElement>('video,audio') : null;
  const set = (values: Record<string, unknown>) => setAttrs(pos, values)(view.state, view.dispatch);
  const done = () => {
    setWriting(false);
    view.focus();
  };
  return (
    <Float at={gallery ? atPictureInRow(view, pos) : picture || attrs.kind === 'video' ? onPicture(atNode(view, pos)) : atNode(view, pos)}
      side={gallery ? 'bottom' : 'top'} inside={() => (view.isDestroyed ? null : view.dom.getBoundingClientRect())} class={writing ? 'rt-form' : 'rt-tools'}>
      {writing ? (
        <form aria-label={file ? t('richtext.Panels.name') : t('richtext.Panels.alt_text')} onSubmit={(e) => {
          e.preventDefault();
          // A link without words could not be seen.
          set({ [words]: field.current?.value.trim() || (attrs.kind === 'file' ? attrs.name : '') });
          done();
        }} onKeyDown={(e) => {
          if (e.key !== 'Escape') return;
          e.preventDefault();
          done();
        }}>
          <label for={id}>{file ? t('richtext.Panels.name') : t('richtext.Panels.alt_text')}</label>
          <Input ref={field} id={id} defaultValue={attrs[words]} maxLength={500} aria-describedby={`${id}-note`} />
          <p id={`${id}-note`} class="rt-note">
            {file ? (player ? t('richtext.Panels.read_out_to_people_who', { noun }) : t('richtext.Panels.what_visitors_read_on_the'))
              : t('richtext.Panels.say_what_the_picture_shows')}
          </p>
          <div class="rt-actions">
            <Button variant="ghost" onClick={done}>{t('richtext.Panels.cancel')}</Button>
            <Button type="submit" variant="primary">{t('richtext.Panels.save')}</Button>
          </div>
        </form>
      ) : (
        <Bar label={noun[0].toUpperCase() + noun.slice(1)} onEscape={() => view.focus()}>
          {player && <Tool label={t('richtext.Panels.play_or_pause_the', { noun })} onClick={() => void (player.paused ? player.play().catch(() => {}) : player.pause())}>{t('richtext.Panels.play')}</Tool>}
          {!gallery && (!file || attrs.kind === 'video') && <Menu label={t('richtext.Panels.size')} text={SIZE_NAMES.find((s) => s.value === attrs.size)?.label ?? t('richtext.Panels.original_size')} one onClose={() => view.focus()}
            items={SIZE_NAMES.map((s) => ({ id: s.label, label: s.label, checked: s.value === attrs.size, run: () => set({ size: s.value }) }))} />}
          {picture && <Tool label={attrs.alt ? t('richtext.Panels.alt_text_2', { alt: attrs.alt }) : t('richtext.Panels.no_alt_text_yet')} class={attrs.alt ? '' : 'is-missing'} onClick={() => setWriting(true)}>{t('richtext.Panels.alt_text')}</Tool>}
          {file && <Tool label={attrs.name ? t('richtext.Panels.name_2', { name: attrs.name }) : t('richtext.Panels.no_name_yet')} class={attrs.name ? '' : 'is-missing'} onClick={() => setWriting(true)}>{t('richtext.Panels.name')}</Tool>}
          {picture && <Tool label={t('richtext.Panels.link')} icon="link" pressed={!!attrs.href} onClick={() => editLink(pos)} />}
          {(picture || file) && replace && <Tool label={t('richtext.Panels.replace', { noun })} onClick={() => replace(pos)}>{t('richtext.Panels.replace_2')}</Tool>}
          {gallery && (
            <>
              <Tool label={t('richtext.Panels.move_earlier')} icon="back" disabled={!moveBlock(-1)(state)} onClick={() => run(moveBlock(-1))} />
              <Tool label={t('richtext.Panels.move_later')} icon="on" disabled={!moveBlock(1)(state)} onClick={() => run(moveBlock(1))} />
              <Menu label={t('richtext.Panels.pictures_in_a_row')} text={t('richtext.Panels.n_in_a_row', { n: gallery.node.attrs.columns })} one onClose={() => view.focus()}
                items={[2, 3, 4, 5].map((columns) => ({ id: String(columns), label: String(columns), checked: columns === gallery.node.attrs.columns, run: () => setAttrs(gallery.pos, { columns })(view.state, view.dispatch) }))} />
              {pictures && <Tool label={t('richtext.Panels.add_pictures')} icon="plus" onClick={pictures} />}
            </>
          )}
          <Tool label={t('richtext.Panels.remove_2', { noun })} icon="trash" onClick={() => {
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
      <Bar label={t('richtext.Panels.table')} onEscape={() => view.focus()}>
        <Tool label={t('richtext.Panels.add_a_row_below')} onClick={() => run(addRowAfter)}><Icon name="plus" />{t('richtext.Panels.row')}</Tool>
        <Tool label={t('richtext.Panels.add_a_column_after')} onClick={() => run(addColumnAfter)}><Icon name="plus" />{t('richtext.Panels.column')}</Tool>
        <Tool label={t('richtext.Panels.first_row_is_a_heading')} pressed={hasHeadingRow(table.node)} onClick={() => run(toggleHeadingRow)}>{t('richtext.Panels.heading_row')}</Tool>
        <Menu label={t('richtext.Panels.more_table_tools')} icon="more" onClose={() => view.focus()} items={[
          item('row-above', t('richtext.Panels.add_a_row_above'), addRowBefore),
          item('column-before', t('richtext.Panels.add_a_column_before'), addColumnBefore),
          item('merge', t('richtext.Panels.merge_selected_cells'), mergeCells),
          item('split', t('richtext.Panels.split_cell'), splitCell),
          item('row', t('richtext.Panels.remove_row'), deleteRow, true),
          item('column', t('richtext.Panels.remove_column'), deleteColumn, true),
          item('table', t('richtext.Panels.remove_table'), deleteTable, true),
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
    <div class="rt-find" role="search" aria-label={t('richtext.Panels.find_in_text')} onKeyDown={(e) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      close();
    }}>
      <Input ref={input} type="text" aria-label={t('richtext.Panels.find_in_text')} placeholder={t('richtext.Panels.find_in_text')} autocomplete="off" enterKeyHint="search"
        onInput={(e) => find(view, e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key !== 'Enter') return;
          e.preventDefault();
          step(view, e.shiftKey ? -1 : 1);
        }} />
      <output aria-live="polite">{query.trim() ? (hits.length ? t('richtext.Panels.of', { value: at + 1, count: hits.length }) : t('richtext.Panels.not_found')) : ''}</output>
      <Tool label={t('richtext.Panels.previous_match')} icon="up" disabled={!hits.length} onClick={() => step(view, -1)} />
      <Tool label={t('richtext.Panels.next_match')} icon="down" disabled={!hits.length} onClick={() => step(view, 1)} />
      <Tool label={t('richtext.Panels.close_find')} icon="close" onClick={close} />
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
        <div ref={list} id={id} role="listbox" aria-label={t('richtext.Panels.blocks')} onMouseDown={(e) => e.preventDefault()}>
          {hits.map((block, i) => (
            <div key={block.id} id={`${id}-${block.id}`} role="option" aria-selected={i === open.at} onClick={() => choose(view, block)}>
              <Icon name={block.icon} />
              <span>{block.title}<small>{block.hint}</small></span>
            </div>
          ))}
        </div>
      ) : (
        <p class="rt-note" role="status">{t('richtext.Panels.no_block_called', { query: open.query })}</p>
      )}
    </Float>
  );
}
