import { onCLS, onINP, onLCP } from 'web-vitals';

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
  // Only the updated opt-in tag passes a single Gesso slug. Never send a query or fragment.
  const match =
    script?.hasAttribute('data-pages') &&
    /^\/([a-z0-9-]+)?\/?$/.exec(location.pathname.replace(/\/index\.html$/, '/'));
  const slug = match ? (match[1] ?? '') : undefined;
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
