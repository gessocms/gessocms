import { useEffect, useState } from 'preact/hooks';
import { Shell } from './shell';
import { loadPages } from './shell/lazyPages';
import { onBack } from './ui/back';
import { t } from './words';

function pageId() {
  return new URLSearchParams(location.search).get('page') || null;
}

export function App() {
  const [Dashboard, setDashboard] = useState<typeof import('./pages/Dashboard').Dashboard | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    const fail = () => setError(t('app.App.couldnt_load_the_page'));
    const open = async (initial: boolean) => {
      setError(null);
      // `?edit` behind an address of the site: the server knows what stands there.
      const path = new URLSearchParams(location.search).get('open');
      if (path) return location.replace('/api/editor/open?path=' + encodeURIComponent(path));
      if (new URLSearchParams(location.search).has('connect')) {
        const url = './consent.js';
        const mod = import.meta.env.DEV ? await import('./connect/Consent') : await import(/* @vite-ignore */ url);
        setDashboard(() => mod.Consent);
        return;
      }
      const id = pageId();
      if (!id && !(import.meta.env.DEV && (await import('./api/client')).useMockApi())) {
        const url = './dashboard.js?v=2';
        const mod = import.meta.env.DEV ? await import('./pages/Dashboard') : await import(/* @vite-ignore */ url);
        setDashboard(() => mod.Dashboard);
        return;
      }
      const pages = await loadPages();
      const page = await pages.openPage(id, initial ? 'replace' : 'none');
      if (id && !page) fail();
    };
    void open(true).catch(fail);
    return onBack(() => void open(false).catch(fail));
  }, []);
  if (Dashboard) return <Dashboard />;
  if (!import.meta.env.DEV && !pageId()) return <p class="load-error">{error || t('app.App.opening_dashboard')}</p>;
  return <Shell error={error} />;
}
