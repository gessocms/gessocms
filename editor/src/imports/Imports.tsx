import { useEffect, useState } from 'preact/hooks';
import { Button, Table } from '../ui/controls';
import { can } from '../state/role';
import { follow, go, useSearch } from '../ui/route';
import { listJobs, type JobRow } from './api';
import { JobView } from './JobView';
import { isActive } from './logic';
import { Discard, State } from './parts';
import { Start } from './Start';
import './imports.css';
import { readable } from '../ui/time';
import { LoadError } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { t } from '../words';

const urlOf = (id: string) => '?tab=Import&import=' + encodeURIComponent(id);

function Earlier({ siteId, noted }: { siteId: string; noted: (demo?: string) => void }) {
  const [jobs, setJobs] = useState<JobRow[]>();
  const [failed, fail] = useState(false);
  const [round, again] = useState(0);
  const [leaving, leave] = useState<JobRow>();
  useEffect(() => {
    const controller = new AbortController();
    listJobs(siteId, controller.signal).then(
      ({ imports, demo }) => { setJobs(imports); noted(demo); fail(false); },
      () => { if (!controller.signal.aborted) fail(true); },
    );
    return () => controller.abort();
  }, [siteId, round]);
  // Others may import too, and reading a file takes a moment.
  useEffect(() => {
    if (!jobs?.some(isActive)) return;
    const timer = setTimeout(() => again((n) => n + 1), 3000);
    return () => clearTimeout(timer);
  }, [jobs]);
  if (failed) return <LoadError retry={() => again((n) => n + 1)}>{t('imports.Imports.failed')}</LoadError>;
  if (!jobs) return <Skeleton label={t('imports.Imports.loading_earlier_imports')} />;
  if (!jobs.length) return null;
  return <section class="settings-section">
    <h2>{t('imports.Imports.your_imports')}</h2>
    <Table caption={t('imports.Imports.your_imports')} class="import-jobs">
      <thead><tr><th scope="col">{t('imports.Imports.from')}</th><th scope="col">{t('imports.Imports.state')}</th><th scope="col">{t('imports.Imports.added')}</th><th scope="col"><span class="sr-only">{t('imports.Imports.actions')}</span></th></tr></thead>
      <tbody>{jobs.map((job) => <tr key={job.id}>
        <td><a href={urlOf(job.id)} onClick={follow}>{job.source}</a>{job.format && <small>{job.format}</small>}</td>
        <td><State job={job} /></td>
        <td><time dateTime={new Date(job.created_at).toISOString()}>{readable(job.created_at)}</time>{job.by && <small>{job.by}</small>}</td>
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
  if (!can('manageSchema') || !can('edit')) return <Screen about={t('imports.Imports.only_people_who_may_change')} />;
  if (id) return <JobView key={id} id={id} siteId={siteId} />;
  return <Screen form class="settings-screen import" about={t('imports.Imports.bring_your_posts_pages_and')}>
    {demo && <p><strong>{demo}</strong></p>}
    <Start siteId={siteId} feeds={!demo} open={(job) => go(urlOf(job.id))} />
    <Earlier siteId={siteId} noted={noted} />
  </Screen>;
}
