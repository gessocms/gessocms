import { Traffic } from './Traffic';
import { useState } from 'preact/hooks';
import { request } from '../api/request';
import { Select, Table } from '../ui/controls';
import { Skeleton, TabList } from '../ui/kit';
import { LoadError, startAgain, useLoaded, useScreen } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { dayOf } from '../ui/time';
import './analytics.css';
import { t } from '../words';

type Props = { siteId: string; writer: boolean };
// Plain paths, not `new URL(path, import.meta.url)`: Vite resolves that form to
// Seo.tsx on a disk that ignores case and ships the source file.
const loadGoogle = (): Promise<typeof import('./Seo')> => {
  const url = './seo.js';
  return import.meta.env.DEV ? import('./Seo') : import(/* @vite-ignore */ url);
};
const loadServices = (): Promise<typeof import('./Services')> => {
  const url = './services.js';
  return import.meta.env.DEV ? import('./Services') : import(/* @vite-ignore */ url);
};

function Google(props: Props) {
  const { screen, failed } = useScreen(loadGoogle);
  if (failed) return <LoadError retry={startAgain}>{t('pages.Analytics.could_not_load_reload_the')}</LoadError>;
  return screen ? <screen.Seo {...props} /> : <Skeleton label={t('pages.Analytics.loading')} />;
}

function Services(props: Props) {
  const { screen, failed } = useScreen(loadServices);
  if (failed) return <LoadError retry={startAgain}>{t('pages.Analytics.could_not_load_reload_the')}</LoadError>;
  return screen ? <screen.Services {...props} /> : <Skeleton label={t('pages.Analytics.loading')} />;
}

/** Counting with a service of somebody else, for the few who have one. */
function Others(props: Props) {
  const [open, show] = useState(false);
  return (
    <details class="analytics-others" onToggle={(event) => show(event.currentTarget.open)}>
      <summary>{t('pages.Analytics.count_with_another_service')}</summary>
      {open && <Services {...props} />}
    </details>
  );
}

type Day = [day: number, created: number, edits: number, publishes: number];

/** What the people of the site did, day by day. */
function Work({ siteId, days }: { siteId: string; days: string }) {
  const { value: rows, error, reload } = useLoaded(
    (signal) => request<{ rows: Day[] }>(`/sites/${encodeURIComponent(siteId)}/analytics?days=${days}`, { signal }).then((body) => body.rows), [siteId, days]);
  if (error) return <LoadError retry={reload}>{t('pages.Analytics.couldnt_load_activity')}</LoadError>;
  if (!rows) return <Skeleton label={t('pages.Analytics.loading_2')} />;
  return (
    <>
      <div class="report-stats">
        {[t('pages.Analytics.pages_created'), t('pages.Analytics.edits'), t('pages.Analytics.publishes')].map((label, i) => (
          <div key={label}>
            {label}
            <strong>{rows.reduce((sum, row) => sum + row[i + 1], 0).toLocaleString()}</strong>
          </div>
        ))}
      </div>
      {rows.length ? (
        <Table caption={t('pages.Analytics.daily_publishing_activity')}>
          <thead>
            <tr>
              {[t('pages.Analytics.day'), t('pages.Analytics.created'), t('pages.Analytics.edits'), t('pages.Analytics.publishes')].map((label) => (
                <th scope="col" key={label}>{label}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(([day, ...counts]) => (
              <tr key={day}>
                <td>{dayOf(day)}</td>
                {counts.map((count, i) => <td key={i}>{count.toLocaleString()}</td>)}
              </tr>
            ))}
          </tbody>
        </Table>
      ) : <p>{t('pages.Analytics.no_publishing_activity_in_this')}</p>}
    </>
  );
}

const VIEWS = [
  { id: 'visitors', label: t('pages.Analytics.visitors') },
  { id: 'speed', label: t('pages.Analytics.speed') },
  { id: 'google', label: t('pages.Analytics.google') },
  { id: 'work', label: t('pages.Analytics.your_work') },
] as const;

export function Analytics(props: Props) {
  const [view, open] = useState<(typeof VIEWS)[number]['id']>('visitors');
  const [days, change] = useState('7');
  return (
    <Screen class="analytics" actions={view !== 'google' && (
      <Select aria-label={t('pages.Analytics.reporting_period')} value={days} onChange={(e) => change(e.currentTarget.value)}>
        {['7', '30', '90'].map((n) => <option key={n} value={n}>{t('pages.Analytics.last_days', { n })}</option>)}
      </Select>
    )}>
      <TabList label={t('pages.settingsTabs.analytics')} tabs={VIEWS} open={view} onOpen={open}>
        {view === 'google' ? <Google {...props} />
          : view === 'work' ? <Work siteId={props.siteId} days={days} />
          : <Traffic key={view} siteId={props.siteId} days={days} speed={view === 'speed'} />}
        {view === 'visitors' && <Others {...props} />}
      </TabList>
    </Screen>
  );
}
