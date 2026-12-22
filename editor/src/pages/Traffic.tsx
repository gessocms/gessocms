import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Table } from '../ui/controls';
import { withApproval } from './approvals';
import { exportNote } from './exportNote';

type Report = {
  owner: boolean;
  enabled: boolean;
  today: number;
  pages: [string | null, string | null, string | null, number][];
  days: [number, number][];
  vitals: Record<string, { n: number; p75: number | null }>;
};

const vitalThresholds = { lcp: [2500, 4000], inp: [200, 500], cls: [0.1, 0.25] } as const;
export function rateVital(key: keyof typeof vitalThresholds, p75: number | null) {
  const [goodMax, needsMax] = vitalThresholds[key];
  return p75 === null ? 'empty' : p75 <= goodMax ? 'good' : p75 <= needsMax ? 'needs' : 'poor';
}

const vitalNames = ['lcp', 'inp', 'cls'] as const;

function DailyViews({ today, days, entries }: { today: number; days: number; entries: Report['days'] }) {
  const counts = new Map(entries);
  const rows = Array.from({ length: days }, (_, i) => {
    const day = today + 1 - days + i;
    const date = new Date(day * 86400000).toISOString().slice(0, 10);
    return { date, count: counts.get(day) ?? 0 };
  });
  const max = Math.max(1, ...rows.map(({ count }) => count));
  return (
    <>
      <figure class="traffic-chart">
        <figcaption>Daily views · UTC</figcaption>
        <div class="traffic-chart-plot" aria-hidden="true">
          <div class="traffic-chart-axis">
            <span>{max.toLocaleString()}</span>
            <span>0</span>
          </div>
          <div class="traffic-chart-bars">
            {rows.map(({ date, count }) => (
              <span key={date} title={`${date} · ${count.toLocaleString()} views`}>
                <i style={{ height: `${(count / max) * 100}%` }} />
              </span>
            ))}
          </div>
          <div class="traffic-chart-dates">
            <span>{rows[0].date}</span>
            <span>{rows[rows.length - 1].date}</span>
          </div>
        </div>
      </figure>
      <details>
        <summary>View daily counts</summary>
        <Table caption="Daily page views in UTC">
          <thead>
            <tr>
              <th scope="col">Date</th>
              <th scope="col">Views</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ date, count }) => (
              <tr key={date}>
                <th scope="row">{date}</th>
                <td>{count.toLocaleString()}</td>
              </tr>
            ))}
          </tbody>
        </Table>
      </details>
    </>
  );
}

export function Traffic({ siteId, days }: { siteId: string; days: string }) {
  const path = '/sites/' + encodeURIComponent(siteId) + '/metrics';
  const [page, filter] = useState('');
  const [data, set] = useState<Report>();
  const [error, fail] = useState(false);
  const [busy, wait] = useState(false);
  const [version, refresh] = useState(0);
  const [note, tell] = useState('');
  useEffect(() => {
    const c = new AbortController();
    set(undefined);
    fail(false);
    fetch('/api/editor' + path + '?days=' + days + (page ? '&page=' + encodeURIComponent(page) : ''), { signal: c.signal })
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((v) => {
        if (!Array.isArray(v.pages) || !Number.isInteger(v.today)) throw Error();
        if (!c.signal.aborted) set(v);
      })
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [path, days, version, page]);
  async function toggle(enabled: boolean) {
    if (
      !enabled &&
      !confirm('Stop collecting measurements and permanently delete this site’s page views and Web Vitals?')
    )
      return;
    wait(true);
    try {
      const done = await withApproval('manageSettings', null, (extra) =>
        request<{ staticExport?: string }>(path, { method: 'PUT', headers: extra, body: { enabled } }),
      );
      if (!done) return;
      const { staticExport } = done.value;
      tell(exportNote(staticExport));
      filter('');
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
  const selected = data.pages.find(([id]) => id === page);
  const all = data.pages.reduce((sum, row) => sum + row[3], 0);
  const total = data.days.reduce((sum, [, count]) => sum + count, 0);
  return (
    <>
      <article>
        <div class="traffic-head">
          <h3>Page views{page && ' · ' + (selected?.[1] || 'Selected page')}</h3>
          {page && <Button onClick={() => filter('')}>All pages</Button>}
        </div>
        {data.enabled ? (
          <>
            <strong class="view-count">{total.toLocaleString()}</strong>
            {total ? (
              <DailyViews today={data.today} days={Number(days)} entries={data.days} />
            ) : (
              <p>No views received for this period.</p>
            )}
          </>
        ) : (
          <p>Collection is off. A site owner can enable anonymous page views and Core Web Vitals.</p>
        )}
        {data.owner && (
          <details open={!data.enabled}>
            <summary>Measurement settings</summary>
            <p>
              Gesso adds a small script to the pages it serves. Each page load gets a new random ID. Gesso stores no
              cookies and no full addresses, and respects Do Not Track.
            </p>
            {data.enabled && (
              <>
                <p>
                  ZIP exports and deploys to static hosts leave the script out, because nothing there can receive the
                  numbers. For your own pages on this address, add:
                </p>
                <pre>{`<script type="module" src="/editor/assets/metrics.js" data-site="${siteId}" data-pages></script>`}</pre>
              </>
            )}
            <Button disabled={busy} onClick={() => toggle(!data.enabled)}>
              {data.enabled ? 'Disable and delete data' : 'Enable measurements'}
            </Button>
          </details>
        )}
        <p role="status">{note}</p>
      </article>
      {data.enabled && !page && all > 0 && (
        <article>
          <h3>Views by page</h3>
          <p>Select a page to filter the chart and Core Web Vitals.</p>
          <Table caption="Page traffic">
            <thead>
              <tr>
                <th scope="col">Page</th>
                <th scope="col">Views</th>
                <th scope="col">Share</th>
              </tr>
            </thead>
            <tbody>
              {data.pages.map(([id, title, slug, count]) => (
                <tr key={id ?? 'other'}>
                  <th scope="row">
                    {id ? (
                      <Button variant="ghost" onClick={() => filter(id)}>
                        {title} · /{slug}
                      </Button>
                    ) : (
                      'Unassigned'
                    )}
                  </th>
                  <td>{count.toLocaleString()}</td>
                  <td>{((count * 100) / all).toFixed(1)}%</td>
                </tr>
              ))}
            </tbody>
          </Table>
          {data.pages.some((row) => !row[0]) && (
            <p>
              Unassigned views come from pages that are not published in Gesso, or from tags added by hand.
            </p>
          )}
        </article>
      )}
      {data.enabled && (
        <article>
          <h3>Core Web Vitals</h3>
          <p>75th percentile across reported page loads. INP requires an interaction.</p>
          <div class="report-stats">
            {vitalNames.map((key) => {
              const { p75, n } = data.vitals[key];
              const rating = rateVital(key, p75);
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
                  <div class={`traffic-rating traffic-rating--${rating}`}>
                    {{ empty: 'No data', good: 'Good', needs: 'Needs improvement', poor: 'Poor' }[rating]}
                  </div>
                  <small>
                    {n.toLocaleString()} {n === 1 ? 'sample' : 'samples'}
                  </small>
                </div>
              );
            })}
          </div>
        </article>
      )}
    </>
  );
}
