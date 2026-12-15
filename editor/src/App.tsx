import { useEffect, useState } from 'preact/hooks';
import { MediaButton } from './media/Trigger';
import { Shell } from './shell';
import { loadPages } from './shell/lazyPages';

function pageId() {
  return new URLSearchParams(location.search).get('page') || null;
}

export function App() {
  const [Dashboard, setDashboard] = useState<typeof import('./pages/Dashboard').Dashboard | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    const fail = () => setError("Couldn't load the page.");
    const open = async (initial: boolean) => {
      setError(null);
      const id = pageId();
      if (!id && !(import.meta.env.DEV && (await import('./api/client')).useMockApi())) {
        const url = './dashboard.js';
        const mod = import.meta.env.DEV ? await import('./pages/Dashboard') : await import(/* @vite-ignore */ url);
        setDashboard(() => mod.Dashboard);
        return;
      }
      const pages = await loadPages();
      const page = await pages.openPage(id, initial ? 'replace' : 'none');
      if (id && !page) fail();
    };
    const onPop = () => void open(false).catch(fail);
    void open(true).catch(fail);
    addEventListener('popstate', onPop);
    return () => removeEventListener('popstate', onPop);
  }, []);
  if (Dashboard) return <Dashboard media={<MediaButton />} />;
  if (!import.meta.env.DEV && !pageId()) return <p class="load-error">{error || 'Opening dashboard…'}</p>;
  return <Shell error={error} />;
}
