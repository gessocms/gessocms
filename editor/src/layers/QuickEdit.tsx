import type { VNode } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { host } from '../panels/design/host';
import type { Node } from '../state';
import type { PickedImage } from '../media/api';
import { CHOICES, type Choice } from '../blocks/menu';
import { blockName, blockOf, type BlockKind } from '../blocks/registry';
import { sectionOp, SECTIONS } from '../sections/catalogue';
import { insertOp, makeBlock } from './blocks';
import { extraText, nodeLabel } from './label';
import { t } from '../words';

const SIGNS: Partial<Record<BlockKind, string>> = {
  heading: 'H',
  text: 'T',
  button: '▭',
  link: '↗',
  image: '▧',
  embed: '▣',
  icon: '★',
  video: '▶',
  divider: '—',
  accordion: '⌄',
  form: '▤',
  'collection-list': '☰',
  part: '◫',
};
/** What a writer works with. Most boxes are for building the page. */
function written(kind: string): boolean {
  const block = blockOf(kind);
  return kind === 'collection-list' || (!!block && (!block.box || !!block.plain));
}
/** The logo and the menu belong to the header and the footer. */
const OFFERED = CHOICES.filter(({ kind }) => written(kind) && kind !== 'logo' && kind !== 'menu');

/** A block somebody can edit. A list holds those that every one of its items shows. */
interface Entry {
  node: Node;
  inside: Entry[];
}

export function entries(node: Node): Entry[] {
  const inside = node.children.flatMap(entries);
  if (node.kind === 'collection-list') return [{ node, inside }];
  if (node.kind === 'part') return [{ node, inside: [] }];
  return written(node.kind) ? [{ node, inside: [] }, ...inside] : inside;
}

const everyNode = (list: Entry[]): Node[] => list.flatMap(({ node, inside }) => [node, ...everyNode(inside)]);

/** What stands for a block in the list: its words, or the field it shows. */
export function told(node: Node, label: string): string {
  const text = extraText(node) || label;
  const field = node.kind === 'collection-list' ? text : /^\{(.+)\}$/.exec(text)?.[1];
  return field ? field[0].toUpperCase() + field.slice(1) : text;
}

type Picker = typeof import('../media/MediaPicker').MediaPicker;
type Fields = typeof import('../panels/design/ContentFields').ContentFields;
type Props = { root: Node; selection: string | null; writer: boolean };

export function QuickEdit({ root, selection, writer }: Props) {
  const { store, useDoc } = host();
  const parts = useDoc((s) => s.parts);
  const [picker, setPicker] = useState<{ View: Picker; replace?: string }>();
  const [Fields, setFields] = useState<Fields | null>(null);
  const [error, setError] = useState('');
  const [move, setMove] = useState<typeof import('./move') | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const active = useRef<HTMLDivElement>(null);
  /** The block that was just added, until somebody writes in it. */
  const added = useRef<string | null>(null);
  const items = entries(root);
  const selected = everyNode(items).find(item => item.id === selection);

  useEffect(() => {
    const url = './contentFields.js';
    void (import.meta.env.DEV ? import('../panels/design/ContentFields') : import(/* @vite-ignore */ url)).then((m) =>
      setFields(() => m.ContentFields),
    );
  }, []);

  useEffect(() => {
    const item = active.current;
    if (!item) return;
    // Its fields load after it opens. Later it grows as somebody types, and must stay where it is.
    const watch = new ResizeObserver(() => {
      const writing = item.contains(document.activeElement?.closest('fieldset') ?? null);
      if (!writing || added.current === selection) item.scrollIntoView({ block: 'nearest' });
    });
    watch.observe(item);
    return () => watch.disconnect();
  }, [selection]);

  // Somebody who adds a block writes in it next.
  useEffect(() => {
    if (added.current !== selection) added.current = null;
    if (!Fields || !added.current) return;
    active.current?.scrollIntoView({ block: 'nearest' });
    const field = active.current?.querySelector<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>(
      'input, textarea, select',
    );
    field?.focus();
    if (field && 'select' in field) field.select();
  }, [selection, Fields]);

  useEffect(() => {
    const url = './move.js';
    void (import.meta.env.DEV ? import('./move') : import(/* @vite-ignore */ url)).then(
      (m) => setMove(() => m),
      () => {},
    );
  }, []);

  const choose = async (replace?: string) => {
    setError('');
    try {
      const url = './media.js';
      const mod = import.meta.env.DEV ? await import('../media/MediaPicker') : await import(/* @vite-ignore */ url);
      setPicker({ View: mod.MediaPicker, replace });
    } catch {
      setError(t('layers.QuickEdit.couldnt_open_the_media_library'));
    }
  };

  const add = ({ kind, start }: Pick<Choice, 'kind' | 'start'>, image?: PickedImage) => {
    dialog.current?.close();
    if (kind === 'image' && !image) return void choose();
    const node = makeBlock(kind, undefined, start);
    if (node.kind === 'image' && image) node.props = { src: image.src, alt: image.alt };
    const op = insertOp(root, selection, node, !!selected);
    if (!op) return setError(t('layers.QuickEdit.choose_a_different_place_to'));
    added.current = node.id;
    store.apply([op]);
    store.select(node.id);
  };

  const addSection = (id: string) => {
    dialog.current?.close();
    const op = sectionOp(root, selection, id);
    if (!op) return setError(t('layers.QuickEdit.this_section_could_not_be'));
    const first = entries(op.node)[0]?.node.id ?? op.node.id;
    added.current = first;
    store.apply([op]);
    store.select(first);
  };

  const row = ({ node, inside }: Entry): VNode => {
    const label = blockName(node.kind);
    const words = node.kind === 'part' ? nodeLabel(node, parts) : told(node, label);
    const open = node.id === selection;
    return <div key={node.id} class="quick-item" ref={open ? active : undefined} onInput={() => (added.current = null)}>
      <button class="quick-row" aria-expanded={open} onClick={() => store.select(open ? null : node.id)}>
        <i aria-hidden="true">{SIGNS[node.kind as BlockKind] ?? '▫'}</i>
        <span><small>{label}</small><strong>{words}</strong></span>
      </button>
      {open && <fieldset disabled={!writer}>
        {node.kind === 'image' && <button onClick={() => void choose(node.id)}>{t('layers.QuickEdit.choose_image')}</button>}
        {Fields && <Fields node={node} canEdit={writer} />}
        <div class="quick-order">
          {(['up', 'down'] as const).map(dir => {
            const op = move?.siblingMoveOp(root, node.id, dir) ?? null;
            return <button key={dir} disabled={!op} onClick={() => op && store.apply([op])}>{t('layers.QuickEdit.move', { dir })}</button>;
          })}
          <button onClick={() => {
            if (confirm(t('layers.QuickEdit.remove_this') + label.toLowerCase() + '?')) {
              store.apply([{ op: 'remove', id: node.id }]);
              store.select(null);
            }
          }}>{t('layers.QuickEdit.remove')}</button>
        </div>
      </fieldset>}
      {inside.length > 0 && <details class="quick-inside" open={everyNode(inside).some((each) => each.id === selection) || undefined}>
        <summary>{t('layers.QuickEdit.what_each_item_shows', { count: everyNode(inside).length })}</summary>
        {inside.map(row)}
      </details>}
    </div>;
  };

  return <div class="quick">
    <header>
      <h2>{t('layers.QuickEdit.page_content')}</h2>
      {writer && <button class="quick-add" onClick={() => dialog.current?.showModal()}>{t('layers.QuickEdit.add')}</button>}
    </header>
    <p>{writer ? t('layers.QuickEdit.click_text_on_the_page') : t('layers.QuickEdit.choose_an_item_to_view')}</p>
    {error && <p role="alert">{error}</p>}
    {!items.length && <p>{t('layers.QuickEdit.theres_no_editable_content_here')}</p>}
    {items.map(row)}
    <dialog ref={dialog} class="insert-sheet" aria-label={t('layers.QuickEdit.add_content')}>
      <header><h2>{t('layers.QuickEdit.add_content')}</h2><button aria-label={t('layers.QuickEdit.close')} onClick={() => dialog.current?.close()}>×</button></header>
      <p>{selected ? t('layers.QuickEdit.insert_after') + (extraText(selected) || blockName(selected.kind)) + '”' :
        selection && selection !== root.id ? t('layers.QuickEdit.add_to_the_selected_section') : t('layers.QuickEdit.add_to_the_end_of')}</p>
      {OFFERED.map((choice) =>
        <button class="quick-row" key={choice.id} onClick={() => add(choice)}>
          <i aria-hidden="true">{SIGNS[choice.kind] ?? '▫'}</i><span><strong>{choice.name}</strong><small>{choice.about}</small></span>
        </button>)}
      <h3>{t('layers.QuickEdit.ready_made_sections')}</h3>
      {SECTIONS.map(({ id, name, about }) =>
        <button class="quick-row" key={id} onClick={() => addSection(id)}>
          <i aria-hidden="true">▤</i><span><strong>{name}</strong><small>{about}</small></span>
        </button>)}
    </dialog>
    {picker && <picker.View onClose={() => setPicker(undefined)} onPick={image => {
      setPicker(undefined);
      const id = picker.replace;
      if (!id) return add({ kind: 'image' }, image);
      store.apply([{ op: 'set', id, prop: 'src', value: image.src }, { op: 'set', id, prop: 'alt', value: image.alt }]);
    }} />}
  </div>;
}
