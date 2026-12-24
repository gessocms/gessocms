import { useEffect, useMemo, useState } from 'preact/hooks';
import { loadBound, type Shown } from '../../canvas/bound';
import type { Anchor } from './anchor';
import {
  bindPart, describeSource, formatsFor, PART_NAMES, partsOf, partSource, sameSource, sampleTree, scopesAt, setFormat, shownAt, sourcesFor, unbindPart,
  type Part,
} from './bind';
import { knownCollections, loadCollections } from './collections';
import { host } from './host';
import { Popover } from './Popover';
import { t } from '../../words';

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

  useEffect(() => {
    if (!page?.siteId) return;
    let live = true;
    fail(false);
    loadCollections(page.siteId).then((next) => live && setAll(next), () => live && !all && fail(true));
    return () => {
      live = false;
    };
  }, [page?.siteId, attempt]);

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

  return (
    <Popover label={t('panels.design.BindMenu.show_a_field')} anchor={anchor} filled={!!groups.length} close={close}>
      <header>
        {parts.length > 1 ? (
          <div class="bind-parts" role="group" aria-label={t('panels.design.BindMenu.part_of_the_block')}>
            {parts.map((p) => (
              <button type="button" key={p} aria-pressed={p === part} onClick={() => setPart(p)}>
                {PART_NAMES[p]}{partSource(node, p) && <i title={t('panels.design.BindMenu.connected')} />}
              </button>
            ))}
          </div>
        ) : <strong>{t('panels.design.BindMenu.from_a_field', { PART_NAMES: PART_NAMES[part] })}</strong>}
        <button type="button" class="bind-close" aria-label={t('panels.design.BindMenu.close')} onClick={close}>×</button>
      </header>
      {many && <input type="search" class="g-input" aria-label={t('panels.design.BindMenu.search_fields')} placeholder={t('panels.design.BindMenu.search_fields')} value={query} onInput={(e) => search(e.currentTarget.value)} />}
      <div class="bind-list">
        {failed && <p role="alert">{t('panels.design.BindMenu.couldnt_load_the_fields')} <button type="button" class="d-link" onClick={() => retry(attempt + 1)}>{t('panels.design.BindMenu.try_again')}</button></p>}
        {!failed && !all && <p role="status">{t('panels.design.BindMenu.loading_fields')}</p>}
        {all && !groups.length && <p>{scopesAt(page, id, all).length ? t('panels.design.BindMenu.this_collection_has_no_field') : t('panels.design.BindMenu.put_this_block_in_a')}</p>}
        {!!groups.length && !hits.length && <p role="status">{t('panels.design.BindMenu.no_field_matches', { query: query.trim() })}</p>}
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
                  {part === 'image' && value?.image?.src ? <img src={value.image.src} alt="" /> : <small>{shown || (value ? t('panels.design.BindMenu.empty') : '')}</small>}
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
              {t('panels.design.BindMenu.written_as')}
              <select class="g-select" value={format} onChange={(e) => store.apply(setFormat(node, e.currentTarget.value))}>
                <option value="">{t('panels.design.BindMenu.as_stored')}</option>
                {formats.map((f) => <option key={f.value} value={f.value}>{f.label}</option>)}
              </select>
            </label>
          )}
          <button type="button" class="d-link" onClick={disconnect}>
            {part === 'text' ? t('panels.design.BindMenu.disconnect_and_keep_the_text') : part === 'image' ? t('panels.design.BindMenu.disconnect_and_keep_the_image') : t('panels.design.BindMenu.disconnect_and_keep_it_as')}
          </button>
        </footer>
      )}
    </Popover>
  );
}
