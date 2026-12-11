import { useEffect, useState } from 'preact/hooks';
import { api } from './api';
import { Shell } from './shell';
import { store } from './state';

export function App() {
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    const wanted = new URLSearchParams(location.search).get('page');
    const load = wanted
      ? api.getPage(wanted)
      : api.listPages().then((pages) => (pages[0] ? api.getPage(pages[0].id) : null));
    load
      .then((page) => {
        if (cancelled) return;
        if (page) store.load(page);
      })
      .catch(() => {
        if (!cancelled) setError("Couldn't load the page.");
      });
    return () => {
      cancelled = true;
    };
  }, []);
  return <Shell error={error} />;
}
