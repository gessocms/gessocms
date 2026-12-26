import type { ComponentType } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { loadAddonBlocks } from '../blocks/addons';
import { addonNames, blockLabel } from '../canvas/kinds';
import { can } from '../state/role';
import { store, useDoc, type Node, type Op } from '../state';
import { extraText, nodeLabel } from './label';
import { t } from '../words';

const EMPTY = new Set<string>();
type LayerDrag = {
  down: (e: PointerEvent) => void;
  move: (e: PointerEvent) => void;
  up: () => void;
  cancel: () => void;
  altMove: (id: string, dir: 'up' | 'down') => void;
};

export function LayersPanel() {
  // Order and nesting are design. Everyone else gets the texts and pictures alone.
  const designer = can('design');
  const page = useDoc((s) => s.page);
  const selection = useDoc((s) => s.selection);
  const also = useDoc((s) => s.also);
  const problems = useDoc((s) => s.bound?.problems);
  const parts = useDoc((s) => s.parts);
  const [Tools, setTools] = useState<ComponentType | null>(null);
  const [editErr, setEditErr] = useState(false);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(EMPTY);
  const dragRef = useRef<LayerDrag | null>(null);
  const liveRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let live = true;
    const url = './edit.js';
    const moveUrl = './move.js';
    if (designer) void (import.meta.env.DEV ? import('./move') : import(/* @vite-ignore */ moveUrl)).then(
      (m) => {
        if (!live) return;
        dragRef.current = m.createLayerDrag({
          apply: (op: Op) => store.apply([op]),
          select: (id: string) => store.select(id),
          root: () => store.getState().page?.root,
          say: (msg: string) => {
            if (liveRef.current) liveRef.current.textContent = msg;
          },
        });
      },
      () => {},
    );
    const load = () => (import.meta.env.DEV ? import('./EditTools') : import(/* @vite-ignore */ url));
    load().then(
      (m) => {
        if (!live) return;
        setTools(() => m.EditTools);
      },
      () => {
        if (live) setEditErr(true);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const treeRef = useRef<HTMLDivElement>(null);

  const rows = useMemo(() => {
    if (!page) return [] as { node: Node; level: number }[];
    const out: { node: Node; level: number }[] = [];
    walk(page.root, 1, collapsed, out);
    return out;
  }, [page?.root, collapsed]);

  // Blocks of add-ons have names of their own, which the site says.
  const [, named] = useState(0);
  const nameless = rows.some(({ node }) => node.kind === 'addon' && !addonNames.has(node.props.block));
  useEffect(() => {
    if (nameless && page?.siteId) loadAddonBlocks(page.siteId).then(() => named((n) => n + 1), () => {});
  }, [nameless, page?.siteId]);

  // Something selected elsewhere may be in a collapsed branch.
  useEffect(() => {
    if (!page || !selection) return;
    const above: string[] = [];
    const find = (node: Node): boolean =>
      node.id === selection || (node.children.some(find) && above.push(node.id) > 0);
    find(page.root);
    setCollapsed((prev) => (above.some((id) => prev.has(id)) ? new Set([...prev].filter((id) => !above.includes(id))) : prev));
  }, [selection]);

  // Bring the selected row into view, or do it when the panel opens.
  const listed = rows.some((r) => r.node.id === selection);
  useEffect(() => {
    const tree = treeRef.current;
    if (!tree || !listed) return;
    let shown = false;
    const watch = new ResizeObserver(() => {
      if (!shown) tree.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' });
      shown = tree.offsetHeight > 0;
    });
    watch.observe(tree);
    return () => watch.disconnect();
  }, [selection, listed]);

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

  const onKeyDown = (e: KeyboardEvent) => {
    const id = selection ?? rows[0]?.node.id;
    if (!id) return;
    const i = rows.findIndex((r) => r.node.id === id);
    if (i < 0) return;
    const row = rows[i];
    const kids = row.node.children.length > 0;
    const open = kids && !collapsed.has(row.node.id);

    if (e.shiftKey) return;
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
      dragRef.current?.altMove(id, e.key === 'ArrowUp' ? 'up' : 'down');
      requestAnimationFrame(() => focusRow(id));
    }
  };

  if (!page) {
    return (
      <div class="slot slot-layers panel-wait" role="status" aria-label={t('layers.EditTools.loading_content')}><i /><i /><i /></div>
    );
  }

  return (
    <div class="layers-panel">
      {editErr ? <p class="load-error" role="alert">{t('layers.LayersPanel.couldnt_load_editing_tools')}</p> : Tools ? <Tools /> : null}
      {designer && <>
      <p id="layers-hint" class="sr-only">
        {t('layers.LayersPanel.drag_to_reorder_altarrow_moves')}
      </p>
      <div ref={liveRef} class="sr-only" aria-live="polite" />
      <div
        ref={treeRef}
        role="tree"
        aria-multiselectable
        aria-label={t('layers.LayersPanel.page_layers')}
        aria-describedby="layers-hint"
        class="layers-tree"
        data-title={t('shell.Shell.layers')}
        onKeyDown={onKeyDown}
      >
        {rows.map(({ node, level }, i) => {
          const kids = node.children.length > 0;
          const open = kids && !collapsed.has(node.id);
          const extra = node.kind === 'part' ? parts?.[node.props.part]?.name : extraText(node);
          const problem = problems?.[node.id];
          const selected = selection === node.id;
          const tab = selected || (!selection && i === 0) ? 0 : -1;
          return (
            <div
              key={node.id}
              role="treeitem"
              class="layer"
              tabIndex={tab}
              aria-label={problem ? t('layers.LayersPanel.connection_broken', { block: nodeLabel(node, parts), problem }) : nodeLabel(node, parts)}
              aria-selected={selected || !!also?.includes(node.id)}
              aria-expanded={kids ? open : undefined}
              aria-level={level}
              data-layer-id={node.id}
              data-kind={node.kind}
              style={{ paddingLeft: 8 + (level - 1) * 12 + 'px' }}
              onPointerDown={(e) => {
                if ((e.shiftKey || e.metaKey || e.ctrlKey) && selection && !e.button) {
                  const all = [selection, ...(also ?? [])];
                  const ids = all.includes(node.id) ? all.filter((id) => id !== node.id) : [...all, node.id];
                  return globalThis.__gesso?.act?.({ what: 'also', ids });
                }
                if (!(e.target as HTMLElement).closest('[data-twist]')) store.select(node.id);
                dragRef.current?.down(e);
              }}
              onPointerMove={(e) => dragRef.current?.move(e)}
              onPointerUp={() => dragRef.current?.up()}
              onPointerCancel={() => dragRef.current?.cancel()}
              onLostPointerCapture={() => dragRef.current?.cancel()}
            >
              {kids ? (
                <button
                  type="button"
                  class="layer-twist"
                  data-twist=""
                  aria-label={open ? t('layers.LayersPanel.collapse') : t('layers.LayersPanel.expand')}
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
              <span class="layer-kind" title={blockLabel(node)}>{blockLabel(node)}</span>
              {extra ? <span class="layer-extra">{extra}</span> : null}
              {problem && <span class="layer-broken" title={problem}>!</span>}
            </div>
          );
        })}
      </div>
      </>}
    </div>
  );
}

function walk(node: Node, level: number, collapsed: ReadonlySet<string>, out: { node: Node; level: number }[]): void {
  out.push({ node, level });
  if (!node.children.length || collapsed.has(node.id)) return;
  for (const c of node.children) walk(c, level + 1, collapsed, out);
}
