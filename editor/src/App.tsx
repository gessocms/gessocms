import { useEffect, useState } from 'preact/hooks';
import { Shell } from './shell';
import { Failed } from './shell/Failed';
import { loadPages } from './shell/lazyPages';
import { onBack } from './ui/back';
import { t } from './words';

function pageId() {
  return new URLSearchParams(location.search).get('page') || null;
}

export function App() {
  const [Dashboard, setDashboard] = useState<typeof import('./pages/Dashboard').Dashboard | null>(null);
  const [error, setError] = useState<string | null>(null);
  const again = () => location.reload();
  useEffect(() => {
    const fail = (cause?: unknown) => setError(cause instanceof Error && cause.message === '403' ? t('app.App.outside') : t('app.App.couldnt_load_the_page'));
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
  // The page that brought this says that Gesso opens, until there is something to show.
  if (!import.meta.env.DEV && !pageId()) return error ? <Failed retry={again}>{error}</Failed> : null;
  return <Shell error={error} retry={again} />;
}
