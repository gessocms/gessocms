import { useEffect, useState } from 'preact/hooks';
import { Shell } from './shell';
import { loadPages } from './shell/lazyPages';

function pageIdFromSearch(search = location.search): string | null {
  return new URLSearchParams(search).get('page') || null;
}

async function httpFirstPage(): Promise<unknown> {
  const wanted = pageIdFromSearch();
  const read = async (id: string) => {
    const res = await fetch(`/api/editor/pages/${encodeURIComponent(id)}`);
    if (!res.ok) throw new Error(String(res.status));
    return res.json();
  };
  if (wanted) return read(wanted);
  const res = await fetch('/api/editor/pages');
  if (!res.ok) throw new Error(String(res.status));
  const body: unknown = await res.json();
  const id =
    body && typeof body === 'object' && 'pages' in body && Array.isArray((body as { pages: { id?: unknown }[] }).pages)
      ? (body as { pages: { id?: unknown }[] }).pages[0]?.id
      : undefined;
  return typeof id === 'string' ? read(id) : null;
}

function firstPage(): Promise<unknown> {
  if (import.meta.env.DEV) {
    return import('./api').then(({ api }) => {
      const wanted = pageIdFromSearch();
      return wanted ? api.getPage(wanted) : api.listPages().then((p) => (p[0] ? api.getPage(p[0].id) : null));
    });
  }
  return httpFirstPage();
}

export function App() {
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    const fail = () => {
      if (!cancelled) setError("Couldn't load the page.");
    };
    const wanted = pageIdFromSearch();
    void firstPage()
      .then((raw) => {
        if (cancelled || raw == null) return;
        const h = globalThis.__gesso;
        if (!h?.replacePage(raw)) throw new Error('invalid page');
        const id = h.store.getState().page?.id;
        if (wanted || !id) return;
        const url = new URL(location.href);
        url.searchParams.set('page', id);
        history.replaceState(null, '', url.pathname + url.search + url.hash);
      })
      .catch(fail);
    const onPop = () => {
      setError(null);
      void loadPages()
        .then((m) => m.openPage(pageIdFromSearch(), 'none'))
        .catch(fail);
    };
    addEventListener('popstate', onPop);
    return () => {
      cancelled = true;
      removeEventListener('popstate', onPop);
    };
  }, []);
  return <Shell error={error} />;
}
