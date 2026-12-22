import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import { loadBound, type Shown } from '../../canvas/bound';
import './bind.css';
import {
  bindPart, describeSource, formatsFor, PART_NAMES, partsOf, partSource, sameSource, sampleTree, scopesAt, setFormat, shownAt, sourcesFor, unbindPart,
  type Part,
} from './bind';
import { knownCollections, loadCollections } from './collections';
import { host } from './host';

export interface Anchor { left: number; top: number; bottom: number }

const WIDTH = 320;
const words = (html: string) => html.replace(/<[^>]+>/g, ' ').replace(/&nbsp;/g, ' ').replace(/&lt;/g, '<').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();

/** Choose the field a part of a block shows. The values are those of the item on the canvas. */
export function BindMenu({ id, part: first, anchor, close }: { id: string; part?: Part; anchor: Anchor; close: () => void }) {
  const { store, useDoc, findNode } = host();
  const page = useDoc((s) => s.page);
  const node = page ? findNode(page.root, id) : undefined;
  const parts = node ? partsOf(node.kind) : [];
  const [part, setPart] = useState<Part>(first ?? parts[0]);
  const [all, setAll] = useState(() => knownCollections(page?.siteId));
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  const [query, search] = useState('');
  const [values, setValues] = useState<Record<string, Shown>>({});
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    if (!page?.siteId) return;
    let live = true;
    fail(false);
    loadCollections(page.siteId).then((next) => live && setAll(next), () => live && !all && fail(true));
    return () => {
      live = false;
    };
  }, [page?.siteId, attempt]);

  useLayoutEffect(() => {
    const el = dialog.current!;
    el.showModal();
    return () => el.close();
  }, []);

  const groups = useMemo(
    () =>
      page && node && all
        ? scopesAt(page, id, all).flatMap((scope) =>
            sourcesFor(part, node.kind, scope, all).map((group) => ({ ...group, collection: scope.collection.slug })),
          )
        : [],
    [page?.root, all, part, id],
  );

  // Fields with only a name say little. Show what each would put here.
  useEffect(() => {
    if (!page || !node || !groups.length) return;
    const request = new AbortController();
    const tree = sampleTree(page, node, part, groups);
    void loadBound(page.id, tree, store.getState().trial ?? {}, request.signal).then((bound) => {
      if (!bound || request.signal.aborted) return;
      setValues(Object.fromEntries(groups.flatMap((g) => g.sources.map((s) => {
        const key = `${g.collection}:${s.source}`;
        return [key, shownAt(bound, tree, key) ?? { hidden: true }];
      }))));
    });
    return () => request.abort();
  }, [groups]);

  // Keep the menu on the screen, on the side of the block with more room.
  useLayoutEffect(() => {
    const el = dialog.current!;
    if (innerWidth <= 560) return el.removeAttribute('style');
    const below = innerHeight - anchor.bottom - 12;
    const above = anchor.top - 12;
    const up = below < 280 && above > below;
    el.style.left = Math.max(8, Math.min(anchor.left, innerWidth - WIDTH - 8)) + 'px';
    el.style.maxHeight = Math.max(200, Math.min(440, up ? above : below)) + 'px';
    el.style.top = up ? '' : Math.max(8, Math.min(anchor.bottom + 4, innerHeight - 208)) + 'px';
    el.style.bottom = up ? innerHeight - anchor.top + 4 + 'px' : '';
  }, [groups.length]);

  // Arrow keys start at what is chosen now.
  useEffect(() => {
    if (groups.length) (dialog.current!.querySelector<HTMLElement>('[aria-current]') ?? dialog.current!.querySelector<HTMLElement>('.bind-option'))?.focus();
  }, [!groups.length]);

  if (!page || !node) return null;
  const binding = node.binding;
  const from = all?.find((c) => c.slug === binding?.collection);
  const source = partSource(node, part);
  const now = source ? describeSource(source, from, all ?? []) : null;
  const wanted = query.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = groups
    .map((g) => ({ ...g, sources: g.sources.filter((s) => wanted.every((w) => `${g.name} ${s.name}`.toLowerCase().includes(w))) }))
    .filter((g) => g.sources.length);
  const many = groups.reduce((n, g) => n + g.sources.length, 0) > 9;
  const formats = part === 'text' && source ? formatsFor(now?.type) : [];
  const format = (node.props as { format?: string }).format ?? '';
  const current = (s: string, collection: string) => binding?.collection === collection && sameSource(from, source, s);
  const disconnect = () => {
    store.apply(unbindPart(node, part, shownAt(store.getState().bound, page.root, id)));
    close();
  };
  const move = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const options = [...dialog.current!.querySelectorAll<HTMLElement>('.bind-option')];
    const at = options.indexOf(document.activeElement as HTMLElement);
    const next = options[at < 0 ? (e.key === 'ArrowDown' ? 0 : options.length - 1) : at + (e.key === 'ArrowDown' ? 1 : -1)];
    if (!next || (document.activeElement as HTMLElement)?.tagName === 'SELECT') return;
    e.preventDefault();
    next.focus();
  };

  return (
    <dialog
      ref={dialog}
      class="bind"
      aria-label="Show a field"
      onCancel={(e) => { e.preventDefault(); close(); }}
      onKeyDown={move}
      onPointerDown={(e) => {
        const r = dialog.current!.getBoundingClientRect();
        const inside = e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
        if (e.target === dialog.current && !inside) close();
      }}
    >
      <header>
        {parts.length > 1 ? (
          <div class="bind-parts" role="group" aria-label="Part of the block">
            {parts.map((p) => (
              <button type="button" key={p} aria-pressed={p === part} onClick={() => setPart(p)}>
                {PART_NAMES[p]}{partSource(node, p) && <i title="Connected" />}
              </button>
            ))}
          </div>
        ) : <strong>{PART_NAMES[part]} from a field</strong>}
        <button type="button" class="bind-close" aria-label="Close" onClick={close}>×</button>
      </header>
      {many && <input type="search" class="g-input" aria-label="Search fields" placeholder="Search fields" value={query} onInput={(e) => search(e.currentTarget.value)} />}
      <div class="bind-list">
        {failed && <p role="alert">Couldn’t load the fields. <button type="button" class="d-link" onClick={() => retry(attempt + 1)}>Try again</button></p>}
        {!failed && !all && <p role="status">Loading fields…</p>}
        {all && !groups.length && <p>{scopesAt(page, id, all).length ? 'This collection has no field that fits here.' : 'Put this block in a collection list to show the fields of its items.'}</p>}
        {!!groups.length && !hits.length && <p role="status">No field matches “{query.trim()}”.</p>}
        {hits.map((group) => (
          <section key={group.collection + group.name} aria-label={group.name}>
            <h3>{group.name}</h3>
            {group.sources.map((s) => {
              const value = values[`${group.collection}:${s.source}`];
              const shown = value && !value.hidden ? (part === 'href' ? value.href : words(value.text ?? '')) : '';
              return (
                <button
                  type="button"
                  key={s.source}
                  class="bind-option"
                  aria-current={current(s.source, group.collection) || undefined}
                  onClick={() => { store.apply(bindPart(node, part, group.collection, s)); close(); }}
                >
                  <span>{s.name}</span>
                  {part === 'image' && value?.image?.src ? <img src={value.image.src} alt="" /> : <small>{shown || (value ? 'Empty' : '')}</small>}
                </button>
              );
            })}
          </section>
        ))}
      </div>
      {source && (
        <footer>
          {formats.length > 0 && (
            <label>
              Written as
              <select class="g-select" value={format} onChange={(e) => store.apply(setFormat(node, e.currentTarget.value))}>
                <option value="">As stored</option>
                {formats.map((f) => <option key={f.value} value={f.value}>{f.label}</option>)}
              </select>
            </label>
          )}
          <button type="button" class="d-link" onClick={disconnect}>
            {part === 'text' ? 'Disconnect and keep the text' : part === 'image' ? 'Disconnect and keep the image' : 'Disconnect and keep it as it is'}
          </button>
        </footer>
      )}
    </dialog>
  );
}
