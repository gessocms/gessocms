import { useEffect, useRef, useState } from 'preact/hooks';
import { createHttpContent, type PageRow } from '../panels/content/api';
import { Button, Dialog, Input } from '../ui/controls';
import { ItemLinks } from './ItemLinks';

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

/** Choose a page or an item of this site to link to. */
export function LinkPicker({ onPick, onClose }: { onPick: (link: { href: string; label: string }) => void; onClose: () => void }) {
  const [pages, setPages] = useState<PageRow[]>([]);
  const [state, setState] = useState<'loading' | 'ready' | 'failed'>('loading');
  const [attempt, retry] = useState(0);
  const [query, setQuery] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);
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
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = pages.filter((p) => words.every((w) => `${p.title} /${p.slug}`.toLowerCase().includes(w)));
  return (
    <Dialog title="Link to a page or an item" class="rt-picker" onDismiss={onClose}>
      <Input ref={input} type="search" aria-label="Search pages and items" placeholder="Search pages and items" value={query} onInput={(e) => setQuery(e.currentTarget.value)} />
      <ul>
        {hits.map((p) => (
          <li key={p.id}>
            <button type="button" onClick={() => onPick({ href: `/${p.slug}`, label: p.title || `/${p.slug}` })}>
              <span>{p.title || 'Untitled page'}</span>
              <small>/{p.slug}</small>
            </button>
          </li>
        ))}
      </ul>
      {state === 'loading' && <p role="status">Loading pages…</p>}
      {state === 'failed' && (
        <p role="alert">
          The pages could not be loaded. <Button onClick={() => retry(attempt + 1)}>Try again</Button>
        </p>
      )}
      {state === 'ready' && !hits.length && <p role="status">{pages.length ? `No page matches “${query.trim()}”.` : 'This site has no pages yet.'}</p>}
      <ItemLinks query={query.trim()} onPick={onPick} />
    </Dialog>
  );
}
