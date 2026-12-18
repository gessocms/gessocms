import { Traffic } from './Traffic';
import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { Button, Select, Table } from '../ui/controls';

function SeoPanel({ siteId, writer }: { siteId: string; writer: boolean }) {
  const [Panel, set] = useState<ComponentType<{ siteId: string; writer: boolean }>>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    const url = new URL('./seo.js', import.meta.url).href;
    const module = import.meta.env.DEV ? import('./Seo') : import(/* @vite-ignore */ url);
    module.then((m) => set(() => m.Seo)).catch(() => fail(true));
  }, []);
  if (failed) return <p role="alert">Could not load SEO checks. Reload the editor to try again.</p>;
  return Panel ? <Panel writer={writer} siteId={siteId} /> : <p>Loading SEO checks…</p>;
}

type Day = [number, number, number, number];
export function Analytics({ siteId, writer }: { siteId: string; writer: boolean }) {
  const base = '/api/editor/sites/' + encodeURIComponent(siteId);
  const [section, select] = useState('Publishing');
  const [days, change] = useState('7');
  const [rows, setRows] = useState<Day[]>();
  const [error, fail] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    setRows(undefined);
    fail(false);
    fetch(base + '/analytics?days=' + days, { signal: c.signal })
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((body) => {
        if (!c.signal.aborted) setRows(body.rows);
      })
      .catch(() => {
        if (!c.signal.aborted) fail(true);
      });
    return () => c.abort();
  }, [base, days]);
  return (
    <section class="extension-view">
      <div class="analysis-tabs">
        {['Publishing', 'Traffic & vitals', 'SEO'].map((name) => (
          <Button
            variant={section === name ? 'primary' : undefined}
            aria-pressed={section === name}
            onClick={() => select(name)}
          >
            {name}
          </Button>
        ))}
        {section !== 'SEO' && (
          <Select aria-label="Reporting period" value={days} onChange={(e) => change(e.currentTarget.value)}>
            {['7', '30', '90'].map((n) => (
              <option value={n}>Last {n} days</option>
            ))}
          </Select>
        )}
      </div>
      {section === 'SEO' ? (
        <SeoPanel writer={writer} siteId={siteId} />
      ) : section === 'Traffic & vitals' ? (
        <Traffic siteId={siteId} days={days} />
      ) : (
        <>
          <h1>Publishing analytics</h1>
          <p>Activity on existing pages, grouped by day in UTC. Only days with activity are shown.</p>
          {error ? (
            <p role="alert">Couldn’t load activity.</p>
          ) : !rows ? (
            <p>Loading…</p>
          ) : (
            <>
              <div class="report-stats">
                {['Pages created', 'Edits', 'Publishes'].map((label, i) => (
                  <div key={label}>
                    {label}
                    <strong>{rows.reduce((sum, row) => sum + row[i + 1], 0)}</strong>
                  </div>
                ))}
              </div>
              {rows.length ? (
                <Table caption="Daily publishing activity">
                  <thead>
                    <tr>
                      {['Day', 'Created', 'Edits', 'Publishes'].map((label) => (
                        <th scope="col">{label}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map(([day, creates, edits, publishes]) => (
                      <tr key={day}>
                        <td>{new Date(day * 86400000).toISOString().slice(0, 10)}</td>
                        <td>{creates}</td>
                        <td>{edits}</td>
                        <td>{publishes}</td>
                      </tr>
                    ))}
                  </tbody>
                </Table>
              ) : (
                <p>No publishing activity in this period.</p>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
