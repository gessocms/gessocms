import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { can } from '../state/role';
import { forgetUnsaved, mayLeave } from '../ui/unsaved';
import { go } from '../ui/route';
import { findItems } from './api';
import { useCollections } from './collectionList';
import { commands, inMenu, matching, type Command } from './commands';
import { Icon, SEARCH } from './Icon';
import { itemUrl, sinceText } from './model';
import { ENOUGH, findTexts, hitCommand } from './texts';
import { firstPost } from './newItem';
import './palette.css';
import { t } from '../words';

/** The server reads every text for an answer, so it is asked once somebody stops typing. */
const PAUSE_MS = 200;
interface Found {
  q: string;
  list: Command[];
  error: string;
  /** Nothing yet, and not everything was read. */
  unread?: boolean;
}

/** The last edited items without a text, and with one every place that has it. */
async function search(site: string, q: string, after: string, signal: AbortSignal): Promise<Omit<Found, 'q' | 'error'>> {
  if (!q) {
    const items = await findItems(site, '', 8, signal);
    return { list: items.map((item): Command => ({
      id: 'item:' + item.id, kind: 'items', name: item.title,
      note: [t('collections.Palette.edited', { updatedAt: sinceText(item.updatedAt) }), item.language].filter(Boolean).join(' · '), collection: item.collectionId, url: itemUrl(item.id),
    })) };
  }
  if (q.length < ENOUGH) return { list: [] };
  const { hits, next, searched: { read, all } } = await findTexts(site, q, after, signal);
  const list = hits.map(hitCommand);
  const unread = read < all;
  if (next) list.push({ id: 'more:' + next, kind: 'found', more: next, name: unread ? t('collections.Palette.go_on', { read: read.toLocaleString(), all: all.toLocaleString() }) : t('collections.Palette.show_more') });
  return { list, unread };
}

/** Everything at the tips of the fingers: make something, find something, go somewhere. */
const KINDS: Record<Command['kind'], string> = { here: t('collections.Palette.on_this_page'), do: t('collections.Palette.make_something_new'), items: t('collections.Palette.last_edited'), found: t('collections.Palette.in_your_site'), collections: t('collections.Palette.collections'), screens: t('collections.Palette.screens') };

export function Palette({ siteId, close, newPage, typed, here = [], leave }: {
  siteId: string;
  close: () => void;
  newPage: () => void;
  /** What was typed before this was there. */
  typed?: () => string;
  /** What can be done with the page that is open, and the way from it to somewhere else. */
  here?: Command[];
  leave?: (url: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  const collections = useCollections(siteId);
  const own = useMemo(() => commands(collections ?? [], can, globalThis.__gesso?.places, inMenu(siteId, 'Other sites')), [collections]);
  const [text, type] = useState('');
  const [found, find] = useState<Found>();
  const [active, move] = useState(0);
  const q = text.trim();
  useLayoutEffect(() => {
    const before = document.activeElement;
    dialog.current!.showModal();
    type((now) => (typed?.() ?? '') + now);
    return () => {
      dialog.current?.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  const asking = useRef<AbortController>(null);
  function ask(after = '') {
    asking.current?.abort();
    const abort = asking.current = new AbortController();
    const before = after ? found!.list.filter((command) => !command.more) : [];
    search(siteId, q, after, abort.signal).then(
      (more) => abort.signal.aborted || find({ q, error: '', ...more, list: [...before, ...more.list] }),
      (cause) => abort.signal.aborted || find({ q, list: before, error: messageOf(cause) }),
    );
  }
  useEffect(() => {
    const timer = setTimeout(() => ask(), q ? PAUSE_MS : 0);
    return () => {
      clearTimeout(timer);
      asking.current?.abort();
    };
  }, [q, siteId]);
  const first = matching(own, q);
  const names = new Map(collections?.map((c) => [c.id, c.name]));
  // The best commands stand above what was found, so Enter never waits for the server.
  const list = [...(q ? matching(here, q) : here.slice(0, 8)), ...first.filter((c) => c.kind === 'do'), ...(found?.list ?? []), ...first.filter((c) => c.kind !== 'do')];
  const at = Math.min(active, list.length - 1);
  const waiting = !found || found.q !== q;
  const count = list.filter((command) => !command.more).length;
  useEffect(() => {
    document.getElementById(`${id}-${at}`)?.scrollIntoView({ block: 'nearest' });
  }, [at]);

  function run(command: Command, tab = false) {
    if (command.run) {
      close();
      command.run();
      return;
    }
    if (command.newPage) {
      close();
      newPage();
      return;
    }
    if (command.posts) {
      close();
      void firstPost(siteId);
      return;
    }
    if (command.more) return waiting ? undefined : ask(command.more);
    const url = command.url!;
    if (tab) return void window.open(url, '_blank', 'noopener');
    if (leave) return leave(url);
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
              if (waiting && ['items', 'found'].includes(list[at].kind)) return;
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
            data-kind={KINDS[command.kind]}
            onPointerMove={() => i !== at && move(i)}
            onClick={(event) => run(command, event.metaKey || event.ctrlKey)}
          >
            <span>{command.name}</span>
            <small>{[names.get(command.collection!), command.note].filter(Boolean).join(' · ')}</small>
            {command.around && <p>{command.around[0]}<mark>{command.around[1]}</mark>{command.around[2]}</p>}
          </li>
        ))}
      </ul>
      <p role="status">
        {found?.error && !waiting ? t('collections.Palette.couldnt_search_your_content', { error: found.error })
        : count ? <span class="sr-only">{count === 1 ? t('collections.Palette.1_result') : t('collections.Palette.results_2', { count })}</span>
        : waiting ? t('collections.Palette.searching')
        : q.length < ENOUGH ? t('collections.Palette.type_more')
        : found.unread ? t('collections.Palette.not_yet', { q })
        : t('collections.Palette.nothing_found_for', { q })}
      </p>
    </dialog>
  );
}
