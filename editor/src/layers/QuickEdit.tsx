import type { VNode } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { host } from '../panels/design/host';
import type { Node } from '../state';
import type { PickedImage } from '../media/api';
import menu from 'virtual:blocks/menu';
import { blockName, OFFERED, blockOf, type BlockKind } from '../blocks/registry';
import { sectionOp, SECTIONS } from '../sections/catalogue';
import { insertOp, makeBlock } from './blocks';
import { extraText, nodeLabel } from './label';

const SIGNS: Partial<Record<BlockKind, string>> = {
  heading: 'H',
  text: 'T',
  button: '▭',
  link: '↗',
  image: '▧',
  embed: '▣',
  'collection-list': '☰',
  part: '◫',
};
/** What a writer adds. Boxes are for building the page. */
const CHOICES = OFFERED.filter((kind) => kind === 'collection-list' || !blockOf(kind)?.box);

/** A block somebody can edit. A list holds those that every one of its items shows. */
interface Entry {
  node: Node;
  inside: Entry[];
}

export function entries(node: Node): Entry[] {
  const inside = node.children.flatMap(entries);
  if (node.kind === 'collection-list') return [{ node, inside }];
  if (node.kind === 'part') return [{ node, inside: [] }];
  return CHOICES.some((kind) => kind === node.kind) ? [{ node, inside: [] }, ...inside] : inside;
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
      setError('Couldn’t open the media library. Try again.');
    }
  };

  const add = (kind: BlockKind, image?: PickedImage) => {
    dialog.current?.close();
    if (kind === 'image' && !image) return void choose();
    const node = makeBlock(kind);
    if (node.kind === 'image' && image) node.props = { src: image.src, alt: image.alt };
    const op = insertOp(root, selection, node, !!selected);
    if (!op) return setError('Choose a different place to insert this block.');
    added.current = node.id;
    store.apply([op]);
    store.select(node.id);
  };

  const addSection = (id: string) => {
    dialog.current?.close();
    const op = sectionOp(root, selection, id);
    if (!op) return setError('This section could not be added. Reload to try again.');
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
        {node.kind === 'image' && <button onClick={() => void choose(node.id)}>Choose image</button>}
        {Fields && <Fields node={node} canEdit={writer} />}
        <div class="quick-order">
          {(['up', 'down'] as const).map(dir => {
            const op = move?.siblingMoveOp(root, node.id, dir) ?? null;
            return <button key={dir} disabled={!op} onClick={() => op && store.apply([op])}>Move {dir}</button>;
          })}
          <button onClick={() => {
            if (confirm('Remove this ' + label.toLowerCase() + '?')) {
              store.apply([{ op: 'remove', id: node.id }]);
              store.select(null);
            }
          }}>Remove</button>
        </div>
      </fieldset>}
      {inside.length > 0 && <details class="quick-inside" open={everyNode(inside).some((each) => each.id === selection) || undefined}>
        <summary>What each item shows ({everyNode(inside).length})</summary>
        {inside.map(row)}
      </details>}
    </div>;
  };

  return <div class="quick">
    <header>
      <h2>Page content</h2>
      {writer && <button class="quick-add" onClick={() => dialog.current?.showModal()}>+ Add</button>}
    </header>
    <p>{writer ? 'Click text on the page to edit it, or choose an item below.' : 'Choose an item to view its content.'}</p>
    {error && <p role="alert">{error}</p>}
    {!items.length && <p>There’s no editable content here yet.</p>}
    {items.map(row)}
    <dialog ref={dialog} class="insert-sheet" aria-label="Add content">
      <header><h2>Add content</h2><button aria-label="Close" onClick={() => dialog.current?.close()}>×</button></header>
      <p>{selected ? 'Insert after “' + (extraText(selected) || blockName(selected.kind)) + '”' :
        selection && selection !== root.id ? 'Add to the selected section' : 'Add to the end of the page'}</p>
      {CHOICES.map((kind) =>
        <button class="quick-row" key={kind} onClick={() => add(kind)}>
          <i aria-hidden="true">{SIGNS[kind] ?? '▫'}</i><span><strong>{blockName(kind)}</strong><small>{menu[kind].about}</small></span>
        </button>)}
      <h3>Ready-made sections</h3>
      {SECTIONS.map(({ id, name, about }) =>
        <button class="quick-row" key={id} onClick={() => addSection(id)}>
          <i aria-hidden="true">▤</i><span><strong>{name}</strong><small>{about}</small></span>
        </button>)}
    </dialog>
    {picker && <picker.View onClose={() => setPicker(undefined)} onPick={image => {
      setPicker(undefined);
      const id = picker.replace;
      if (!id) return add('image', image);
      store.apply([{ op: 'set', id, prop: 'src', value: image.src }, { op: 'set', id, prop: 'alt', value: image.alt }]);
    }} />}
  </div>;
}
