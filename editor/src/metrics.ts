import { onCLS, onINP, onLCP } from 'web-vitals';
import { pagePath } from './pagePath';

type MetricName = 'view' | 'LCP' | 'CLS' | 'INP';

const scriptUrl = new URL(import.meta.url);
const script = Array.from(
  document.querySelectorAll<HTMLScriptElement>('script[type="module"][data-site]'),
).find((element) => element.src === scriptUrl.href);
const site = script?.dataset.site;
const privacy = navigator as Navigator & { globalPrivacyControl?: boolean };

if (
  site &&
  scriptUrl.origin === location.origin &&
  !privacy.globalPrivacyControl &&
  navigator.doNotTrack !== '1' &&
  (window as Window & { doNotTrack?: string }).doNotTrack !== '1' &&
  typeof crypto.randomUUID === 'function'
) {
  const endpoint = `/metrics/${encodeURIComponent(site)}`;
  const view = crypto.randomUUID();
  // Only the updated opt-in tag passes the path of a page. Never send a query or fragment.
  const slug = script?.hasAttribute('data-pages') ? pagePath(location.pathname) : undefined;
  const send = (metric: MetricName, value: number) => {
    void fetch(endpoint, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ view, metric, value, slug: metric === 'view' ? slug : undefined }),
      keepalive: true,
      credentials: 'omit',
      referrerPolicy: 'origin',
    }).catch(() => {});
  };

  send('view', 1);
  onLCP(({ value }) => send('LCP', value));
  onCLS(({ value }) => send('CLS', value));
  onINP(({ value }) => send('INP', value), { reportAllChanges: true });
}
