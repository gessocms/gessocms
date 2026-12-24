import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { can } from '../state/role';
import { forgetUnsaved, mayLeave } from '../ui/unsaved';
import { go } from '../ui/route';
import { findItems } from './api';
import { useCollections } from './collectionList';
import { commands, matching, type Command } from './commands';
import { Icon, SEARCH } from './Icon';
import { besideIt, stateLine } from '../publish/standing';
import { itemUrl, sinceText } from './model';
import './palette.css';
import { t } from '../words';

const PAUSE_MS = 140;
interface Found {
  q: string;
  list: Command[];
  error: string;
}
interface PageRow {
  id: string;
  name: string;
  slug: string;
}

async function search(site: string, q: string, signal: AbortSignal): Promise<Command[]> {
  const [items, pages] = await Promise.all([
    findItems(site, q, q ? 12 : 8, signal),
    q ? request<{ pages: PageRow[] }>(`/dashboard/pages?${new URLSearchParams({ q })}`, { signal }).then((r) => r.pages.slice(0, 8)) : [],
  ]);
  return [
    ...items.map((item): Command => ({
      id: 'item:' + item.id, kind: 'items', name: item.title,
      note: q ? [stateLine(item.standing), ...besideIt(item.standing)].join(' · ') : t('collections.Palette.edited', { updatedAt: sinceText(item.updatedAt) }), words: item.collectionId, url: itemUrl(item.id),
    })),
    ...pages.map((page): Command => ({ id: 'page:' + page.id, kind: 'pages', name: page.name, note: '/' + page.slug, page: page.id })),
  ];
}

/** Everything at the tips of the fingers: make something, find something, go somewhere. */
const KINDS: Record<Command['kind'], string> = { do: t('collections.Palette.make_something_new'), items: t('collections.Palette.items'), pages: t('collections.Palette.pages'), collections: t('collections.Palette.collections'), screens: t('collections.Palette.screens') };

export function Palette({ siteId, close, newPage }: { siteId: string; close: () => void; newPage: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  const collections = useCollections(siteId);
  const own = useMemo(() => commands(collections ?? [], can), [collections]);
  const [text, type] = useState('');
  const [found, find] = useState<Found>();
  const [active, move] = useState(0);
  const q = text.trim();
  useLayoutEffect(() => {
    const before = document.activeElement;
    dialog.current!.showModal();
    return () => {
      dialog.current?.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  useEffect(() => {
    const abort = new AbortController();
    const timer = setTimeout(() => {
      search(siteId, q, abort.signal).then(
        (list) => find({ q, list, error: '' }),
        (cause) => abort.signal.aborted || find({ q, list: [], error: messageOf(cause) }),
      );
    }, q ? PAUSE_MS : 0);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [q, siteId]);
  const first = matching(own, q);
  const names = new Map(collections?.map((c) => [c.id, c.name]));
  // The best commands stand above what was found, so Enter never waits for the server.
  const list = [...first.filter((c) => c.kind === 'do'), ...(found?.list ?? []), ...first.filter((c) => c.kind !== 'do')];
  const at = Math.min(active, list.length - 1);
  const waiting = !found || found.q !== q;
  useEffect(() => {
    document.getElementById(`${id}-${at}`)?.scrollIntoView({ block: 'nearest' });
  }, [at]);

  function run(command: Command, tab = false) {
    if (command.newPage) {
      close();
      newPage();
      return;
    }
    const url = command.url ?? '?page=' + encodeURIComponent(command.page!);
    if (tab) return void window.open(url, '_blank', 'noopener');
    if (command.page) {
      if (!mayLeave()) return;
      forgetUnsaved();
      location.assign(url);
      return;
    }
    close();
    if (go(url)) scrollTo(0, 0);
  }
  return (
    <dialog class="palette" ref={dialog} aria-label={t('collections.Palette.search_and_commands')}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      onClick={(event) => {
        if (event.target === dialog.current) close();
      }}
    >
      <label class="palette-search">
        <Icon path={SEARCH} size={18} />
        <input
          type="text" role="combobox" aria-label={t('collections.Palette.search_content_pages_and_commands')} aria-expanded aria-controls={id + '-list'} aria-autocomplete="list"
          aria-activedescendant={list.length ? `${id}-${at}` : undefined} autocomplete="off" spellcheck={false} autofocus
          placeholder={t('collections.Palette.search_or_type_what_you')} value={text}
          onInput={(event) => {
            type(event.currentTarget.value);
            move(0);
          }}
          onKeyDown={(event) => {
            if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
              event.preventDefault();
              if (list.length) move((at + (event.key === 'ArrowDown' ? 1 : list.length - 1)) % list.length);
            } else if (event.key === 'Enter' && !event.isComposing && list[at]) {
              event.preventDefault();
              // An answer to an earlier text must not be taken for this one.
              if (waiting && ['items', 'pages'].includes(list[at].kind)) return;
              run(list[at], event.metaKey || event.ctrlKey);
            }
          }}
        />
        <button type="button" onClick={close}>{t('collections.Palette.close')}</button>
      </label>
      <ul id={id + '-list'} role="listbox" aria-label={t('collections.Palette.results')}>
        {list.map((command, i) => (
          <li
            key={command.id} id={`${id}-${i}`} role="option" aria-selected={i === at} class={list[i - 1]?.kind === command.kind ? undefined : 'is-first'}
            data-kind={command.kind === 'items' && !found?.q ? t('collections.Palette.last_edited') : KINDS[command.kind]}
            onPointerMove={() => i !== at && move(i)}
            onClick={(event) => run(command, event.metaKey || event.ctrlKey)}
          >
            <span>{command.name}</span>
            <small>{[command.kind === 'items' && names.get(command.words!), command.note].filter(Boolean).join(' · ')}</small>
          </li>
        ))}
      </ul>
      <p role="status">
        {found?.error && !waiting ? t('collections.Palette.couldnt_search_your_content', { error: found.error }) : !list.length ? (waiting ? t('collections.Palette.searching') : t('collections.Palette.nothing_found_for', { q })) : <span class="sr-only">{list.length === 1 ? t('collections.Palette.1_result') : t('collections.Palette.results_2', { count: list.length })}</span>}
      </p>
    </dialog>
  );
}
