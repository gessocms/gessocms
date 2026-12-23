import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Table } from '../ui/controls';
import { can } from '../state/role';
import { follow, go, useSearch } from '../ui/route';
import { listJobs, type JobRow } from './api';
import { JobView } from './JobView';
import { isActive } from './logic';
import { Discard, State } from './parts';
import { Start } from './Start';
import './imports.css';

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const urlOf = (id: string) => '?tab=Import&import=' + encodeURIComponent(id);

function Earlier({ siteId }: { siteId: string }) {
  const [jobs, setJobs] = useState<JobRow[]>();
  const [error, fail] = useState('');
  const [round, again] = useState(0);
  const [leaving, leave] = useState<JobRow>();
  useEffect(() => {
    const controller = new AbortController();
    listJobs(siteId, controller.signal).then(
      (list) => { setJobs(list); fail(''); },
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
  if (error) return <p role="alert">{error} <Button onClick={() => again((n) => n + 1)}>Try again</Button></p>;
  if (!jobs) return <p role="status">Loading earlier imports…</p>;
  if (!jobs.length) return null;
  return <section class="settings-section">
    <h2>Your imports</h2>
    <Table caption="Your imports" class="import-jobs">
      <thead><tr><th scope="col">From</th><th scope="col">State</th><th scope="col">Added</th><th scope="col"><span class="sr-only">Actions</span></th></tr></thead>
      <tbody>{jobs.map((job) => <tr key={job.id}>
        <td><a href={urlOf(job.id)} onClick={follow}>{job.source}</a>{job.format && <small>{job.format}</small>}</td>
        <td><State job={job} /></td>
        <td><time dateTime={new Date(job.created_at).toISOString()}>{when(job.created_at)}</time>{job.by && <small>{job.by}</small>}</td>
        <td>{!isActive(job) && <Button variant="ghost" aria-label={`Delete ${job.source}`} onClick={() => leave(job)}>Delete…</Button>}</td>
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
  // The menu leaves it out for them, but somebody may have sent them the address.
  if (!can('manageSchema') || !can('edit')) return <section class="settings-panel import">
    <header><h1>Import</h1><p>Only people who may change collections can import. Ask an owner of this site.</p></header>
  </section>;
  if (id) return <JobView key={id} id={id} siteId={siteId} />;
  return <section class="settings-panel import">
    <header>
      <h1>Import</h1>
      <p>Bring your posts, pages and pictures over from another system. You see what will be made before anything changes, and you can take it all back afterwards.</p>
    </header>
    <Start siteId={siteId} open={(job) => go(urlOf(job.id))} />
    <Earlier siteId={siteId} />
  </section>;
}
