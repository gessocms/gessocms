import type { Node } from '../state/types';
import { useBuildMode } from '../pages/mode';
import { useEffect, useState } from 'preact/hooks';
import type { GessoHost } from '../state';
import { BLOCK_KINDS, newNodeId, clipUtf8, insertOp, isBlockKind, makeBlock, removeOp } from './blocks';

function copyBlock(n:Node):Node {
  return {...n,id:newNodeId(),children:n.children.map(copyBlock)};
}

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

export function applyTextEdit(id: string, text: string): void {
  const h = host();
  const page = h.store.getState().page;
  if (!page) return;
  const node = h.findNode(page.root, id);
  if (!node) return;
  const value = clipUtf8(text);
  if (node.kind === 'heading' || node.kind === 'text' || node.kind === 'link') {
    if (node.props.text === value) return;
    h.store.apply([{ op: 'set', id, prop: 'text', value }]);
    return;
  }
  if (node.kind === 'button') {
    if (node.props.label === value) return;
    h.store.apply([{ op: 'set', id, prop: 'label', value }]);
  }
}

export function EditTools() {
  const h = host();
  const page = h.useDoc((s) => s.page);
  const selection = h.useDoc((s) => s.selection);
  const writer = h.role === 'owner' || h.role === 'editor';
  const [kind, setKind] = useState('');
  const build = useBuildMode();
  const [blocks,setBlocks] = useState<{name:string;node:Node}[]>([]);
  const site = page?.siteId;
  useEffect(() => {
    if (!writer || !site || !build) return;
    const c = new AbortController();
    setBlocks([]);
    void fetch('/api/editor/sites/'+encodeURIComponent(site)+'/appearance',{signal:c.signal})
      .then(r=>r.json()).then(data=>{if (!c.signal.aborted) setBlocks(data.components ?? [])}).catch(()=>{});
    return () => c.abort();
  },[writer,site,build]);
  const [Quick, setQuick] = useState<typeof import('./QuickEdit').QuickEdit>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    if (build || Quick) return;
    const url = './quick.js';
    void (import.meta.env.DEV ? import('./QuickEdit') : import(/* @vite-ignore */ url))
      .then(m => setQuick(() => m.QuickEdit), () => fail(true));
  }, [build, Quick]);
  if (!page) return null;
  if (!build) return Quick ? <Quick root={page.root} selection={selection} writer={writer} /> :
    <p role="status">{failed ? 'Couldn’t load page content. Try Build or reload.' : 'Loading content…'}</p>;
  const canRemove = writer && selection !== null && selection !== page.root.id;
  return (
    <div class="layers-tools">
      <label class="layers-add">
        Add
        <select
          aria-label="Add block"
          disabled={!writer}
          value={kind}
          onChange={(e) => {
            const v = e.currentTarget.value;
            setKind('');
            const source = v.startsWith('saved-') ? blocks[Number(v.slice(6))] : null;
            const node = source ? copyBlock(source.node) : isBlockKind(v) ? makeBlock(v) : null;
            if (!node) return;
            const op = insertOp(h.store.getState().page?.root ?? page.root, h.store.getState().selection, node);
            if (op) {
              h.store.apply([op]);
              h.store.select(node.id);
            }
          }}
        >
          <option value="">Block</option>
          {BLOCK_KINDS.map((k) => (
            <option key={k.kind} value={k.kind}>
              {k.label}
            </option>
          ))}
          {blocks.length>0 && <optgroup label="Components">{blocks.map((c,i)=><option value={'saved-'+i}>{c.name}</option>)}</optgroup>}
        </select>
      </label>
      <button type="button" class="text-btn" aria-label="Remove block" disabled={!canRemove} onClick={() => {
        const id = h.store.getState().selection;
        const root = h.store.getState().page?.root;
        if (!id || !root) return;
        const op = removeOp(root, id);
        if (op) h.store.apply([op]);
      }}>
        Remove
      </button>
    </div>
  );
}

{
  const h = globalThis.__gesso;
  if (h) h.applyTextEdit = applyTextEdit;
  addEventListener('keydown', (e) => {
    if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.key.toLowerCase() !== 'y') return;
    const el = e.target;
    if (!(el instanceof HTMLElement)) return;
    const tag = el.tagName;
    if (el.isContentEditable || ((tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') && !el.closest('[data-doc-input]'))) return;
    e.preventDefault();
    host().store.redo();
  });
}
