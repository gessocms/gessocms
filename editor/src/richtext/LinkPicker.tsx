import { useEffect, useRef, useState } from 'preact/hooks';
import { loadMediaPicker } from '../media/load';
import { createHttpContent, type PageRow } from '../panels/content/api';
import { Button, Dialog, Input } from '../ui/controls';
import { ItemLinks } from './ItemLinks';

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

/** Choose a page or an item of this site, or a file of the library, to link to. */
export function LinkPicker({ onPick, onClose }: { onPick: (link: { href: string; label: string }) => void; onClose: () => void }) {
  const [pages, setPages] = useState<PageRow[]>([]);
  const [state, setState] = useState<'loading' | 'ready' | 'failed'>('loading');
  const [attempt, retry] = useState(0);
  const [query, setQuery] = useState('');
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
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = pages.filter((p) => words.every((w) => `${p.title} /${p.slug}`.toLowerCase().includes(w)));
  if (Files) return <Files onChoose={(file) => onPick({ href: file.src, label: file.name })} onClose={() => setFiles(null)} />;
  return (
    <Dialog title="Link to a page, an item or a file" class="rt-picker" onDismiss={onClose}>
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
      {error && <p role="alert">{error}</p>}
      <p>
        <Button onClick={() => loadMediaPicker().then((m) => setFiles(() => m.MediaPicker), () => setError('The library could not be opened. Try again.'))}>
          Choose a file from the library
        </Button>
      </p>
    </Dialog>
  );
}
