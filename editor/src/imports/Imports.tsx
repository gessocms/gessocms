import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Table } from '../ui/controls';
import { can } from '../state/role';
import { follow, go, useSearch } from '../ui/route';
import { listJobs, type JobRow } from './api';
import { JobView } from './JobView';
import { isActive } from './logic';
import { Discard, State } from './parts';
import { Start } from './Start';
import './imports.css';
import { t } from '../words';

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const urlOf = (id: string) => '?tab=Import&import=' + encodeURIComponent(id);

function Earlier({ siteId, noted }: { siteId: string; noted: (demo?: string) => void }) {
  const [jobs, setJobs] = useState<JobRow[]>();
  const [error, fail] = useState('');
  const [round, again] = useState(0);
  const [leaving, leave] = useState<JobRow>();
  useEffect(() => {
    const controller = new AbortController();
    listJobs(siteId, controller.signal).then(
      ({ imports, demo }) => { setJobs(imports); noted(demo); fail(''); },
      (cause) => { if (!controller.signal.aborted) fail(messageOf(cause)); },
    );
    return () => controller.abort();
  }, [siteId, round]);
  // Others may import too, and reading a file takes a moment.
  useEffect(() => {
    if (!jobs?.some(isActive)) return;
    const timer = setTimeout(() => again((n) => n + 1), 3000);
    return () => clearTimeout(timer);
  }, [jobs]);
  if (error) return <p role="alert">{error} <Button onClick={() => again((n) => n + 1)}>{t('imports.Imports.try_again')}</Button></p>;
  if (!jobs) return <p role="status">{t('imports.Imports.loading_earlier_imports')}</p>;
  if (!jobs.length) return null;
  return <section class="settings-section">
    <h2>{t('imports.Imports.your_imports')}</h2>
    <Table caption={t('imports.Imports.your_imports')} class="import-jobs">
      <thead><tr><th scope="col">{t('imports.Imports.from')}</th><th scope="col">{t('imports.Imports.state')}</th><th scope="col">{t('imports.Imports.added')}</th><th scope="col"><span class="sr-only">{t('imports.Imports.actions')}</span></th></tr></thead>
      <tbody>{jobs.map((job) => <tr key={job.id}>
        <td><a href={urlOf(job.id)} onClick={follow}>{job.source}</a>{job.format && <small>{job.format}</small>}</td>
        <td><State job={job} /></td>
        <td><time dateTime={new Date(job.created_at).toISOString()}>{when(job.created_at)}</time>{job.by && <small>{job.by}</small>}</td>
        <td>{!isActive(job) && <Button variant="ghost" aria-label={t('imports.Imports.delete', { source: job.source })} onClick={() => leave(job)}>{t('imports.Imports.delete_2')}</Button>}</td>
      </tr>)}</tbody>
    </Table>
    {leaving && <Discard job={leaving} close={() => leave(undefined)} gone={() => {
      setJobs(jobs.filter((job) => job !== leaving));
      leave(undefined);
    }} />}
  </section>;
}

export function Imports({ siteId }: { siteId: string }) {
  const id = new URLSearchParams(useSearch()).get('import');
  const [demo, noted] = useState<string>();
  // The menu leaves it out for them, but somebody may have sent them the address.
  if (!can('manageSchema') || !can('edit')) return <section class="settings-panel import">
    <header><h1>{t('imports.Imports.import')}</h1><p>{t('imports.Imports.only_people_who_may_change')}</p></header>
  </section>;
  if (id) return <JobView key={id} id={id} siteId={siteId} />;
  return <section class="settings-panel import">
    <header>
      <h1>{t('imports.Imports.import')}</h1>
      <p>{t('imports.Imports.bring_your_posts_pages_and')}</p>
    </header>
    {demo && <p><strong>{demo}</strong></p>}
    <Start siteId={siteId} feeds={!demo} open={(job) => go(urlOf(job.id))} />
    <Earlier siteId={siteId} noted={noted} />
  </section>;
}
