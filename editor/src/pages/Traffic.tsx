import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Table } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError } from '../ui/loaded';
import { dayOf } from '../ui/time';
import { withApproval } from './approvals';
import { exportNote } from './exportNote';
import { t } from '../words';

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
const VITALS = { lcp: t('pages.Traffic.shows_its_main_part_after'), inp: t('pages.Traffic.answers_a_click_after'), cls: t('pages.Traffic.moves_while_it_loads_by') };

function DailyViews({ today, days, entries }: { today: number; days: number; entries: Report['days'] }) {
  const counts = new Map(entries);
  const rows = Array.from({ length: days }, (_, i) => {
    const day = today + 1 - days + i;
    return { date: dayOf(day), count: counts.get(day) ?? 0 };
  });
  const max = Math.max(1, ...rows.map(({ count }) => count));
  return (
    <>
      <figure class="traffic-chart">
        <div class="traffic-chart-plot" aria-hidden="true">
          <div class="traffic-chart-axis">
            <span>{max.toLocaleString()}</span>
            <span>0</span>
          </div>
          <div class="traffic-chart-bars">
            {rows.map(({ date, count }) => (
              <span key={date} title={t('pages.Traffic.views', { date, count: count.toLocaleString() })}>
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
        <summary>{t('pages.Traffic.view_daily_counts')}</summary>
        <Table caption={t('pages.Traffic.daily_page_views_in_utc')}>
          <thead>
            <tr>
              <th scope="col">{t('pages.Traffic.date')}</th>
              <th scope="col">{t('pages.Traffic.views_2')}</th>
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

function Vitals({ vitals }: { vitals: Report['vitals'] }) {
  return (
    <>
      <p>{t('pages.Traffic.75th_percentile_across_reported_page')}</p>
      <div class="report-stats">
        {vitalNames.map((key) => {
          const { p75, n } = vitals[key];
          const rating = rateVital(key, p75);
          return (
            <div key={key}>
              <span title={key.toUpperCase()}>{VITALS[key]}</span>
              <strong>
                {p75 === null
                  ? '—'
                  : key === 'cls'
                    ? p75.toLocaleString(undefined, { minimumFractionDigits: 3, maximumFractionDigits: 3 })
                    : key === 'lcp'
                      ? (p75 / 1000).toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + ' s'
                      : Math.round(p75) + t('pages.Traffic.ms')}
              </strong>
              <div class={`traffic-rating traffic-rating--${rating}`}>
                {{ empty: t('pages.Traffic.no_data'), good: t('pages.Traffic.good'), needs: t('pages.Traffic.needs_improvement'), poor: t('pages.Traffic.poor') }[rating]}
              </div>
              <small>
                {n.toLocaleString()} {n === 1 ? t('pages.Traffic.sample') : t('pages.Traffic.samples')}
              </small>
            </div>
          );
        })}
      </div>
    </>
  );
}

/** How often pages were looked at, or with `speed` how fast they were. */
export function Traffic({ siteId, days, speed }: { siteId: string; days: string; speed: boolean }) {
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
      !confirm(t('pages.Traffic.stop_collecting_measurements_and_permane'))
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
  if (error) return <LoadError retry={() => refresh((v) => v + 1)}>{t('pages.Traffic.unable_to_update_traffic_data')}</LoadError>;
  if (!data) return <Skeleton label={t('pages.Traffic.loading_traffic')} />;
  const selected = data.pages.find(([id]) => id === page);
  const all = data.pages.reduce((sum, row) => sum + row[3], 0);
  const total = data.days.reduce((sum, [, count]) => sum + count, 0);
  if (speed && data.enabled) return <Vitals vitals={data.vitals} />;
  return (
    <>
      <section>
        <div class="traffic-head">
          <h2>{t('pages.Traffic.page_views')}{page && ' · ' + (selected?.[1] || t('pages.Traffic.selected_page'))}</h2>
          {page && <Button onClick={() => filter('')}>{t('pages.Traffic.all_pages')}</Button>}
        </div>
        {data.enabled ? (
          <>
            <strong class="view-count">{total.toLocaleString()}</strong>
            {total ? (
              <DailyViews today={data.today} days={Number(days)} entries={data.days} />
            ) : (
              <p>{t('pages.Traffic.no_views_received_for_this')}</p>
            )}
          </>
        ) : (
          <p>{t('pages.Traffic.collection_is_off_a_site')}</p>
        )}
        {data.owner && (
          <details open={!data.enabled}>
            <summary>{t('pages.Traffic.measurement_settings')}</summary>
            <p>
              {t('pages.Traffic.gesso_adds_a_small_script')}
            </p>
            {data.enabled && (
              <>
                <p>
                  {t('pages.Traffic.zip_exports_and_deploys_to')}
                </p>
                <pre>{`<script type="module" src="/editor/assets/metrics.js" data-site="${siteId}" data-pages></script>`}</pre>
              </>
            )}
            <Button disabled={busy} onClick={() => toggle(!data.enabled)}>
              {data.enabled ? t('pages.Traffic.disable_and_delete_data') : t('pages.Traffic.enable_measurements')}
            </Button>
          </details>
        )}
        <p role="status">{note}</p>
      </section>
      {data.enabled && !page && all > 0 && (
        <section>
          <h2>{t('pages.Traffic.views_by_page')}</h2>
          <p>{t('pages.Traffic.select_a_page_to_filter')}</p>
          <Table caption={t('pages.Traffic.page_traffic')}>
            <thead>
              <tr>
                <th scope="col">{t('pages.Traffic.page')}</th>
                <th scope="col">{t('pages.Traffic.views_2')}</th>
                <th scope="col">{t('pages.Traffic.share')}</th>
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
                      t('pages.Traffic.unassigned')
                    )}
                  </th>
                  <td>{count.toLocaleString()}</td>
                  <td>{((count * 100) / all).toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 })}%</td>
                </tr>
              ))}
            </tbody>
          </Table>
          {data.pages.some((row) => !row[0]) && (
            <p>
              {t('pages.Traffic.unassigned_views_come_from_pages')}
            </p>
          )}
        </section>
      )}
    </>
  );
}
