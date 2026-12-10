import { useRef, useState } from 'preact/hooks';
import { kindLabel } from '../canvas/kinds';
import { store, useDoc, type Node } from '../state';
import { extraText, nodeLabel } from './label';
import './layers.css';
import { dropWhere, moveOp, type DropWhere } from './move';

const EMPTY = new Set<string>();

export function LayersPanel() {
  const { page, selection } = useDoc();
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(EMPTY);
  const dragId = useRef<string | null>(null);
  const dragging = useRef(false);
  const startX = useRef(0);
  const startY = useRef(0);
  const drop = useRef<{ el: HTMLElement; where: DropWhere } | null>(null);

  if (!page) {
    return (
      <div class="slot slot-layers">
        <p class="slot-label">Layers</p>
      </div>
    );
  }

  const rows: { node: Node; level: number }[] = [];
  walk(page.root, 1, collapsed, rows);

  const toggle = (id: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const clearDrop = () => {
    if (!drop.current) return;
    drop.current.el.classList.remove('is-drop-before', 'is-drop-after', 'is-drop-inside');
    drop.current = null;
  };

  const onPointerDown = (e: PointerEvent) => {
    const row = e.currentTarget as HTMLElement;
    if ((e.target as HTMLElement).closest('[data-twist]')) return;
    const id = row.getAttribute('data-layer-id');
    if (!id) return;
    store.select(id);
    if (id === page.root.id) return;
    dragId.current = id;
    dragging.current = false;
    startX.current = e.clientX;
    startY.current = e.clientY;
    row.setPointerCapture(e.pointerId);
  };

  const onPointerMove = (e: PointerEvent) => {
    const id = dragId.current;
    if (!id) return;
    const dx = e.clientX - startX.current;
    const dy = e.clientY - startY.current;
    if (!dragging.current) {
      if (dx * dx + dy * dy < 16) return;
      dragging.current = true;
    }
    const hit = document.elementFromPoint(e.clientX, e.clientY);
    const row = hit instanceof Element ? hit.closest('[data-layer-id]') : null;
    if (!(row instanceof HTMLElement) || row.getAttribute('data-layer-id') === id) {
      clearDrop();
      return;
    }
    const r = row.getBoundingClientRect();
    const where = dropWhere(row.getAttribute('data-kind') || '', e.clientY - r.top, r.height);
    if (drop.current?.el === row && drop.current.where === where) return;
    clearDrop();
    row.classList.add('is-drop-' + where);
    drop.current = { el: row, where };
  };

  const onPointerUp = () => {
    const id = dragId.current;
    const wasDrag = dragging.current;
    const target = drop.current;
    dragId.current = null;
    dragging.current = false;
    clearDrop();
    const root = store.getState().page?.root;
    if (!wasDrag || !id || !target || !root) return;
    const targetId = target.el.getAttribute('data-layer-id');
    if (!targetId) return;
    const op = moveOp(root, id, targetId, target.where);
    if (op) store.apply([op]);
  };

  return (
    <div class="layers-panel">
      <div role="tree" aria-label="Page layers" class="layers-tree">
        {rows.map(({ node, level }) => {
          const kids = node.children.length > 0;
          const open = kids && !collapsed.has(node.id);
          const extra = extraText(node);
          return (
            <div
              key={node.id}
              role="treeitem"
              class="layer"
              aria-label={nodeLabel(node)}
              aria-selected={selection === node.id}
              aria-expanded={kids ? open : undefined}
              aria-level={level}
              data-layer-id={node.id}
              data-kind={node.kind}
              style={{ paddingLeft: 8 + (level - 1) * 12 + 'px' }}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={onPointerUp}
            >
              <span
                class={kids ? 'layer-twist' : 'layer-twist is-leaf'}
                data-twist={kids ? '' : undefined}
                onPointerDown={
                  kids
                    ? (e) => {
                        e.stopPropagation();
                        toggle(node.id);
                      }
                    : undefined
                }
              >
                {kids ? (open ? '▾' : '▸') : ''}
              </span>
              <span class="layer-kind">{kindLabel(node.kind)}</span>
              {extra ? <span class="layer-extra">{extra}</span> : null}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function walk(node: Node, level: number, collapsed: ReadonlySet<string>, out: { node: Node; level: number }[]): void {
  out.push({ node, level });
  if (!node.children.length || collapsed.has(node.id)) return;
  for (const c of node.children) walk(c, level + 1, collapsed, out);
}
