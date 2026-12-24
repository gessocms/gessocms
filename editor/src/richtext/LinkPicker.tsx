import { Fragment } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { loadMediaPicker } from '../media/load';
import { createHttpContent, type PageRow } from '../panels/content/api';
import { Button, Dialog, Input } from '../ui/controls';
import { useFound, type Target } from './links';
import './linkPicker.css';
import { t } from '../words';

type Library = typeof import('../media/MediaPicker').MediaPicker;

const LIMIT = 1000;

async function* sitePages(): AsyncGenerator<PageRow[]> {
  const api = createHttpContent();
  const [site] = await api.listSites();
  let after: string | undefined;
  for (let n = 0; site && n < LIMIT; ) {
    const { pages, next_after } = await api.listPages(site.id, after);
    n += pages.length;
    yield pages;
    if (!next_after) return;
    after = next_after;
  }
}

/** The arrow keys go through everything that can be chosen, and back to the search. */
function step(event: KeyboardEvent, box: HTMLElement): void {
  const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (!by) return;
  const stops = [...box.querySelectorAll<HTMLElement>('input[type=search], li button')];
  const next = stops[stops.indexOf(document.activeElement as HTMLElement) + by];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

/** Choose a page or an item of this site, or a file of the library, to link to. */
export function LinkPicker({ words: start = '', onPick, onClose, onType }: {
  /** What to look for at first. */
  words?: string;
  onPick: (link: { href: string; label: string }) => void;
  onClose: () => void;
  /** For somewhere else, when there is an input for addresses. */
  onType?: () => void;
}) {
  const [pages, setPages] = useState<PageRow[]>([]);
  const [state, setState] = useState<'loading' | 'ready' | 'failed'>('loading');
  const [attempt, retry] = useState(0);
  const [query, setQuery] = useState(start);
  const [Files, setFiles] = useState<Library | null>(null);
  const [error, setError] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), [Files]);
  useEffect(() => {
    let live = true;
    setState('loading');
    setPages([]);
    void (async () => {
      try {
        for await (const more of sitePages()) {
          if (!live) return;
          setPages((all) => [...all, ...more]);
        }
        if (live) setState('ready');
      } catch {
        if (live) setState('failed');
      }
    })();
    return () => {
      live = false;
    };
  }, [attempt]);
  const q = query.trim();
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = pages
    .filter((p) => words.every((w) => `${p.title} /${p.slug}`.toLowerCase().includes(w)))
    .map(({ id, title, slug }): Target => ({
      id, href: `/${slug}`, label: title || `/${slug}`, title: (title || t('richtext.LinkPicker.untitled_page')) + (slug ? '' : t('richtext.LinkPicker.home_page')), note: `/${slug}`,
    }));
  const found = useFound(q);
  const groups = [['', hits], [t('richtext.LinkPicker.items'), found?.items ?? []], [t('richtext.LinkPicker.files'), found?.files ?? []]] as const;
  const pick = ({ href, label }: Target) => onPick({ href, label });
  /** What Enter takes, once everything has answered for the words that are there now. */
  const settled = found?.q === q && state !== 'loading';
  const first = q && (settled || hits.length) ? groups.find(([, list]) => list.length)?.[1][0] : undefined;
  const [eager, hurry] = useState(false);
  useEffect(() => {
    if (!eager || !(first || settled)) return;
    hurry(false);
    if (first) pick(first);
  }, [eager, first, settled]);
  if (Files) return <Files onChoose={(file) => onPick({ href: file.src, label: file.name })} onClose={() => setFiles(null)} />;
  return (
    <Dialog title={t('richtext.LinkPicker.link_to_a_page_an')} class="rt-picker" onDismiss={onClose}>
      <div onKeyDown={(e) => step(e, e.currentTarget)}>
        <Input ref={input} type="search" aria-label={t('richtext.LinkPicker.search_pages_items_and_files')} placeholder={t('richtext.LinkPicker.search_pages_items_and_files')} value={query}
          onInput={(e) => {
            setQuery(e.currentTarget.value);
            hurry(false);
          }}
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || e.isComposing) return;
            e.preventDefault();
            if (q) hurry(true);
          }} />
        <div class="rt-found">
          {groups.map(([name, list]) => list.length > 0 && (
            <Fragment key={name}>
              {name && <p id={`link-${name}`}>{name}</p>}
              <ul aria-labelledby={name ? `link-${name}` : undefined} aria-label={name ? undefined : t('richtext.LinkPicker.pages')}>
                {list.map((target) => (
                  <li key={target.id}>
                    <button type="button" class={target === first ? 'is-first' : undefined} onClick={() => pick(target)}>
                      <span>{target.title}</span>
                      <small>{target.note}</small>
                    </button>
                  </li>
                ))}
              </ul>
            </Fragment>
          ))}
          {state === 'loading' && <p role="status">{t('richtext.LinkPicker.loading_pages')}</p>}
          {state === 'failed' && (
            <p role="alert">
              {t('richtext.LinkPicker.the_pages_could_not_be')} <Button onClick={() => retry(attempt + 1)}>{t('richtext.LinkPicker.try_again')}</Button>
            </p>
          )}
          {found && !found.items && <p role="alert">{t('richtext.LinkPicker.the_items_of_your_collections')}</p>}
          {found && !found.files && <p role="alert">{t('richtext.LinkPicker.the_library_could_not_be')}</p>}
          {state === 'ready' && settled && !groups.some(([, list]) => list.length) && <p role="status">{q ? t('richtext.LinkPicker.nothing_matches', { q }) : t('richtext.LinkPicker.this_site_has_no_pages')}</p>}
        </div>
      </div>
      {error && <p role="alert">{error}</p>}
      <p class="rt-picker-more">
        {onType && <Button onClick={onType}>{t('richtext.LinkPicker.type_an_address')}</Button>}
        <Button onClick={() => loadMediaPicker().then((m) => setFiles(() => m.MediaPicker), () => setError(t('richtext.LinkPicker.the_library_could_not_be_2')))}>
          {t('richtext.LinkPicker.choose_a_file_from_the')}
        </Button>
      </p>
    </Dialog>
  );
}
