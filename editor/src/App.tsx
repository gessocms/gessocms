import { useEffect, useState } from 'preact/hooks';
import { openPage, pageIdFromSearch } from './nav';
import { Shell } from './shell';

export function App() {
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    const load = (mode: 'push' | 'replace' | 'none') =>
      openPage(pageIdFromSearch(), mode).catch(() => {
        if (!cancelled) setError("Couldn't load the page.");
      });
    void load('replace');
    const onPop = () => {
      setError(null);
      void load('none');
    };
    addEventListener('popstate', onPop);
    return () => {
      cancelled = true;
      removeEventListener('popstate', onPop);
    };
  }, []);
  return <Shell error={error} />;
}
