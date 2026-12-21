import { useEffect, useRef, useState } from 'preact/hooks';
import { host } from '../panels/design/host';
import type { Node } from '../state';
import type { PickedImage } from '../media/api';
import { insertOp, makeBlock, type BlockKind } from './blocks';
import { extraText } from './label';

const choices = [
  ['heading', 'Heading', 'H', 'Introduce a new topic'],
  ['text', 'Paragraph', 'T', 'Write a passage of text'],
  ['button', 'Button', '▭', 'Add a call to action'],
  ['link', 'Link', '↗', 'Point to another page'],
  ['image', 'Image', '▧', 'Upload or choose a photo'],
  ['embed', 'Embed', '▣', 'YouTube, Vimeo, Maps, or Calendly'],
] as const;

function fields(node: Node): Node[] {
  if (choices.some(([kind]) => kind === node.kind)) return [node];
  return node.children.flatMap(fields);
}

type Picker = typeof import('../media/MediaPicker').MediaPicker;
type Fields = typeof import('../panels/design/ContentFields').ContentFields;
type Props = { root: Node; selection: string | null; writer: boolean };

export function QuickEdit({ root, selection, writer }: Props) {
  const { store } = host();
  const [picker, setPicker] = useState<{ View: Picker; replace?: string }>();
  const [Fields, setFields] = useState<Fields | null>(null);
  const [error, setError] = useState('');
  const [move, setMove] = useState<typeof import('./move') | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const active = useRef<HTMLDivElement>(null);
  const items = fields(root);
  const selected = items.find(item => item.id === selection);

  useEffect(() => {
    const url = './contentFields.js';
    void (import.meta.env.DEV ? import('../panels/design/ContentFields') : import(/* @vite-ignore */ url)).then((m) =>
      setFields(() => m.ContentFields),
    );
  }, []);

  useEffect(() => {
    active.current?.scrollIntoView({ block: 'nearest' });
  }, [selection]);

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
    if (kind === 'text') node.style = { color: 'inherit' };
    if (kind === 'button') node.style = { 'background-color': '#5742cf', color: '#ffffff', padding: '12px 20px', 'border-radius': '8px' };
    const op = insertOp(root, selection, node);
    if (!op) return setError('Choose a different place to insert this block.');
    store.apply([op]);
    store.select(node.id);
    requestAnimationFrame(() => active.current?.querySelector('textarea')?.select());
  };

  return <div class="quick">
    <header>
      <h2>Page content</h2>
      {writer && <button class="quick-add" onClick={() => dialog.current?.showModal()}>+ Add</button>}
    </header>
    <p>{writer ? 'Click text on the page to edit it, or choose an item below.' : 'Choose an item to view its content.'}</p>
    {error && <p role="alert">{error}</p>}
    {!items.length && <p>There’s no editable content here yet.</p>}
    {items.map(node => {
      const [, label, icon] = choices.find(([kind]) => kind === node.kind)!;
      const open = node.id === selection;
      return <div key={node.id} class="quick-item" ref={open ? active : undefined}>
        <button class="quick-row" aria-expanded={open} onClick={() => store.select(open ? null : node.id)}>
          <i aria-hidden="true">{icon}</i>
          <span><small>{label}</small><strong>{extraText(node) || label}</strong></span>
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
      </div>;
    })}
    <dialog ref={dialog} class="insert-sheet" aria-label="Add content">
      <header><h2>Add content</h2><button aria-label="Close" onClick={() => dialog.current?.close()}>×</button></header>
      <p>{selected ? 'Insert after “' + (extraText(selected) || selected.kind) + '”' :
        selection && selection !== root.id ? 'Add to the selected section' : 'Add to the end of the page'}</p>
      {choices.map(([kind, label, icon, detail]) =>
        <button class="quick-row" key={kind} onClick={() => add(kind)}>
          <i aria-hidden="true">{icon}</i><span><strong>{label}</strong><small>{detail}</small></span>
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
