import { useEffect, useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { headers } from './api';

type Report = {
  owner: boolean;
  enabled: boolean;
  days: [number, number][];
  vitals: Record<string, { n: number; p75: number | null }>;
};

export function Traffic({ siteId, days }: { siteId: string; days: string }) {
  const url = '/api/editor/sites/' + encodeURIComponent(siteId) + '/metrics';
  const [data, set] = useState<Report>();
  const [error, fail] = useState(false);
  const [busy, wait] = useState(false);
  const [version, refresh] = useState(0);
  useEffect(() => {
    const c = new AbortController();
    set(undefined);
    fail(false);
    fetch(url + '?days=' + days, { signal: c.signal })
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((v) => {
        if (!c.signal.aborted) set(v);
      })
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [url, days, version]);
  async function toggle(enabled: boolean) {
    if (
      !enabled &&
      !confirm('Stop collecting measurements and permanently delete this site’s page views and Web Vitals?')
    )
      return;
    wait(true);
    try {
      const r = await fetch(url, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify({ enabled }),
      });
      if (!r.ok) throw Error();
      refresh((v) => v + 1);
    } catch {
      fail(true);
    } finally {
      wait(false);
    }
  }
  if (error)
    return (
      <p role="alert">
        Unable to update traffic data. <Button onClick={() => refresh((v) => v + 1)}>Retry</Button>
      </p>
    );
  if (!data) return <p>Loading traffic…</p>;
  const total = data.days.reduce((sum, [, count]) => sum + count, 0);
  return (
    <>
      <article>
        <h3>Page views</h3>
        {data.enabled ? (
          <>
            <strong class="view-count">{total.toLocaleString()}</strong>
            {total ? (
              <details>
                <summary>Daily views · UTC</summary>
                {data.days.map(([day, n]) => (
                  <p key={day}>
                    {new Date(day * 86400000).toISOString().slice(0, 10)} · {n}
                  </p>
                ))}
              </details>
            ) : (
              <p>No views received for this period. Check the installation instructions below.</p>
            )}
          </>
        ) : (
          <p>Collection is off. A site owner can enable anonymous page views and Core Web Vitals.</p>
        )}
        {data.owner && (
          <details open={!data.enabled}>
            <summary>Measurement settings</summary>
            <p>
              Each page load gets a new random ID. No cookies or page URLs are stored. Reports cover up to 90
              days.
            </p>
            {data.enabled && (
              <>
                <p>
                  Add this tag to public pages on the same origin as Gesso. Static exports stay script-free by
                  default.
                </p>
                <pre>{`<script type="module" src="/editor/assets/metrics.js" data-site="${siteId}"></script>`}</pre>
              </>
            )}
            <Button disabled={busy} onClick={() => toggle(!data.enabled)}>
              {data.enabled ? 'Disable and delete data' : 'Enable measurements'}
            </Button>
          </details>
        )}
      </article>
      {data.enabled && (
        <article>
          <h3>Core Web Vitals</h3>
          <p>75th percentile across reported page loads. INP requires an interaction.</p>
          <div class="report-stats">
            {['lcp', 'inp', 'cls'].map((key) => {
              const { p75, n } = data.vitals[key];
              return (
                <div key={key}>
                  {key.toUpperCase()}
                  <strong>
                    {p75 === null
                      ? '—'
                      : key === 'cls'
                        ? p75.toFixed(3)
                        : key === 'lcp'
                          ? (p75 / 1000).toFixed(2) + ' s'
                          : Math.round(p75) + ' ms'}
                  </strong>
                  {n} {n === 1 ? 'sample' : 'samples'}
                </div>
              );
            })}
          </div>
        </article>
      )}
    </>
  );
}
