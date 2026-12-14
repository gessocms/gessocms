import type { ComponentType } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { kindLabel } from '../canvas/kinds';
import { store, useDoc, type Node } from '../state';
import { extraText, nodeLabel } from './label';
import { dropWhere, moveOp, siblingMoveOp, type DropWhere } from './move';

const EMPTY = new Set<string>();

export function LayersPanel() {
  const page = useDoc((s) => s.page);
  const selection = useDoc((s) => s.selection);
  const [Tools, setTools] = useState<ComponentType | null>(null);
  const [editErr, setEditErr] = useState(false);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(EMPTY);
  useEffect(() => {
    let live = true;
    const h = globalThis.__gesso;
    const pending: [string, string][] = [];
    if (h) h.applyTextEdit = (id, text) => pending.push([id, text]);
    const url = './edit.js';
    const load = () => (import.meta.env.DEV ? import('./EditTools') : import(/* @vite-ignore */ url));
    load().then(
      (m) => {
        if (!live) return;
        setTools(() => m.EditTools);
        const apply = m.applyTextEdit;
        if (typeof apply !== 'function') return;
        if (h) h.applyTextEdit = apply;
        for (const [id, text] of pending) apply(id, text);
      },
      () => {
        if (!live) return;
        setEditErr(true);
        if (h) h.applyTextEdit = () => setEditErr(true);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const treeRef = useRef<HTMLDivElement>(null);
  const dragId = useRef<string | null>(null);
  const dragging = useRef(false);
  const startX = useRef(0);
  const startY = useRef(0);
  const drop = useRef<{ el: HTMLElement; where: DropWhere } | null>(null);

  const rows = useMemo(() => {
    if (!page) return [] as { node: Node; level: number }[];
    const out: { node: Node; level: number }[] = [];
    walk(page.root, 1, collapsed, out);
    return out;
  }, [page?.root, collapsed]);

  const toggle = (id: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const focusRow = (id: string) => {
    treeRef.current?.querySelector<HTMLElement>('[data-layer-id="' + CSS.escape(id) + '"]')?.focus();
  };

  const clearDrop = () => {
    if (!drop.current) return;
    drop.current.el.classList.remove('is-drop-before', 'is-drop-after', 'is-drop-inside');
    drop.current = null;
  };

  const cancelDrag = () => {
    dragId.current = null;
    dragging.current = false;
    clearDrop();
  };

  const onPointerDown = (e: PointerEvent) => {
    const row = e.currentTarget as HTMLElement;
    if ((e.target as HTMLElement).closest('[data-twist]')) return;
    const id = row.getAttribute('data-layer-id');
    if (!id) return;
    store.select(id);
    if (!page || id === page.root.id) return;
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

  const onKeyDown = (e: KeyboardEvent) => {
    const id = selection ?? rows[0]?.node.id;
    if (!id) return;
    const i = rows.findIndex((r) => r.node.id === id);
    if (i < 0) return;
    const row = rows[i];
    const kids = row.node.children.length > 0;
    const open = kids && !collapsed.has(row.node.id);

    if (e.key === 'ArrowDown' && !e.altKey) {
      e.preventDefault();
      const next = rows[i + 1];
      if (next) {
        store.select(next.node.id);
        focusRow(next.node.id);
      }
    } else if (e.key === 'ArrowUp' && !e.altKey) {
      e.preventDefault();
      const prev = rows[i - 1];
      if (prev) {
        store.select(prev.node.id);
        focusRow(prev.node.id);
      }
    } else if (e.key === 'ArrowRight' && !e.altKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      if (kids && !open) toggle(row.node.id);
      else if (row.node.children[0]) {
        store.select(row.node.children[0].id);
        focusRow(row.node.children[0].id);
      }
    } else if (e.key === 'ArrowLeft' && !e.altKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      if (kids && open) toggle(row.node.id);
      else {
        for (let j = i - 1; j >= 0; j--) {
          if (rows[j].level === row.level - 1) {
            store.select(rows[j].node.id);
            focusRow(rows[j].node.id);
            break;
          }
        }
      }
    } else if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
      e.preventDefault();
      const root = store.getState().page?.root;
      if (!root) return;
      const op = siblingMoveOp(root, id, e.key === 'ArrowUp' ? 'up' : 'down');
      if (op) store.apply([op]);
      requestAnimationFrame(() => focusRow(id));
    }
  };

  if (!page) {
    return (
      <div class="slot slot-layers">
        <p class="slot-label">Layers</p>
      </div>
    );
  }

  return (
    <div class="layers-panel">
      {editErr ? <p class="load-error" role="alert">Couldn't load editing tools.</p> : Tools ? <Tools /> : null}
      <div ref={treeRef} role="tree" aria-label="Page layers" class="layers-tree" onKeyDown={onKeyDown}>
        {rows.map(({ node, level }, i) => {
          const kids = node.children.length > 0;
          const open = kids && !collapsed.has(node.id);
          const extra = extraText(node);
          const selected = selection === node.id;
          const tab = selected || (!selection && i === 0) ? 0 : -1;
          return (
            <div
              key={node.id}
              role="treeitem"
              class="layer"
              tabIndex={tab}
              aria-label={nodeLabel(node)}
              aria-selected={selected}
              aria-expanded={kids ? open : undefined}
              aria-level={level}
              data-layer-id={node.id}
              data-kind={node.kind}
              style={{ paddingLeft: 8 + (level - 1) * 12 + 'px' }}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={cancelDrag}
            >
              {kids ? (
                <button
                  type="button"
                  class="layer-twist"
                  data-twist=""
                  aria-label={open ? 'Collapse' : 'Expand'}
                  tabIndex={-1}
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    toggle(node.id);
                    (e.currentTarget.parentElement as HTMLElement | null)?.focus();
                  }}
                >
                  {open ? '▾' : '▸'}
                </button>
              ) : (
                <span class="layer-twist is-leaf" />
              )}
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
