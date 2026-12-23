import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { follow, go } from '../ui/route';
import { cancelJob, deleteJob, getJob, resumeJob, undoJob, UndoBlocked, type Job } from './api';
import { count, isActive, linkTo, overall, settled, STEPS } from './logic';
import { Outcome } from './Outcome';
import { Ask, State } from './parts';
import { Review } from './Review';

const START = '?tab=Import';
const WHY: Record<string, string> = {
  edited: 'changed since the import',
  added: 'added to an imported collection',
  value: 'has a value in an imported field',
  refers: 'refers to imported content',
};

function Blocked({ found, close }: { found: UndoBlocked; close: () => void }) {
  return <Dialog title="This import stays for now" class="import-dialog" onDismiss={close}>
    <p>{found.message} Move what you do not need to the trash, or restore the imported version, and try again.</p>
    <ul class="import-list">{found.blockers.map((b) => <li key={b.kind + b.id + b.reason}>
      {b.kind === 'item' || b.kind === 'page' || b.kind === 'item_template'
        ? <a href={linkTo(b.kind, b.id)}>{b.title || 'Untitled'}</a> : <span>{b.title}</span>}
      <small>{WHY[b.reason]}{b.trashed ? ', in the trash' : ''}</small>
    </li>)}</ul>
    {found.total > found.blockers.length && <p>And {(found.total - found.blockers.length).toLocaleString()} more.</p>}
  </Dialog>;
}

function Working({ job }: { job: Job }) {
  if (job.state === 'reading') {
    return <section class="settings-card" aria-busy="true">
      <progress aria-label="Reading the file" />
      <p role="status">{job.is_feed ? 'Fetching the feed and looking through it.' : 'Looking through the file.'} Large sites take a minute.</p>
    </section>;
  }
  const { part, step } = overall(job);
  const undoing = job.state === 'undoing';
  return <section class="settings-card">
    <div class="import-now"><b role="status">{step}</b><span>{Math.floor(part * 100)}%</span></div>
    <progress max={1} value={part} aria-label={undoing ? 'Taking back' : 'Import'} />
    <Steps job={job} />
    <p>You can close this page. The work goes on, and you find it here again.</p>
  </section>;
}

function Steps({ job }: { job: Job }) {
  const undoing = job.is_undo;
  return <dl class="import-steps">{job.progress.filter((p) => p.step !== 'front').map((p) => <div key={p.step}>
    <dt>{STEPS[p.step]}</dt>
    <dd>{settled(p, undoing).toLocaleString()} of {p.total.toLocaleString()}</dd>
  </div>)}</dl>;
}

export function JobView({ id, siteId }: { id: string; siteId: string }) {
  const [job, setJob] = useState<Job>();
  const [lost, lose] = useState('');
  const [error, fail] = useState('');
  const [busy, wait] = useState(false);
  const [asking, ask] = useState<'cancel' | 'undo' | 'delete' | ''>('');
  const [blocked, block] = useState<UndoBlocked>();
  const [round, again] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    getJob(id, controller.signal).then(
      (found) => { setJob(found); lose(''); },
      (cause) => { if (!controller.signal.aborted) lose(messageOf(cause)); },
    );
    return () => controller.abort();
  }, [id, round]);
  useEffect(() => {
    if (!lost && (!job || !isActive(job))) return;
    // A server that starts again is back within seconds.
    const timer = setTimeout(() => again((n) => n + 1), lost ? 5000 : 1000);
    return () => clearTimeout(timer);
  }, [job, lost]);

  async function act(action: () => Promise<Job | undefined>) {
    wait(true);
    fail('');
    try {
      const next = await action();
      if (next) setJob(next);
    } catch (cause) {
      if (cause instanceof UndoBlocked) block(cause);
      else fail(messageOf(cause));
    }
    ask('');
    wait(false);
  }
  const undo = () => act(async () => (await withApproval('delete', null, (headers) => undoJob(id, headers)))?.value);
  const remove = () => act(async () => { await deleteJob(id); go(START); return undefined; });

  const back = <a class="import-back" href={START} onClick={follow}>← All imports</a>;
  if (!job) {
    return <section class="settings-panel import">
      {back}
      {lost ? <p role="alert">{lost} <Button onClick={() => again((n) => n + 1)}>Try again</Button></p> : <p role="status">Opening the import…</p>}
    </section>;
  }
  const { can: may, state } = job;
  const stopped = state === 'cancelled' || state === 'failed';
  return <section class="settings-panel import">
    <header>
      {back}
      <h1>{job.source}</h1>
      <p class="import-about"><State job={job} />{job.format && <span>{job.format}</span>}
        <span>{new Date(job.created_at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}{job.by && ` by ${job.by}`}</span></p>
    </header>
    {lost && <p role="alert">{lost} Trying again…</p>}
    {error && <p role="alert">{error}</p>}
    {isActive(job) && <Working job={job} />}
    {stopped && <section class="settings-card">
      {job.problem ? <p role="alert">{job.problem}</p>
        : <p>{job.is_undo ? 'You stopped before everything was taken back.' : 'You stopped this import. What was made until then is still there.'}</p>}
      {job.started_at !== null && <Steps job={job} />}
      <div class="settings-actions">
        {may.resume && <Button variant="primary" disabled={busy} onClick={() => void act(() => resumeJob(id))}>{job.started_at === null ? 'Try again' : 'Go on'}</Button>}
        {may.skip_missing && <Button disabled={busy} onClick={() => void act(() => resumeJob(id, true))}>Go on without the missing files</Button>}
      </div>
    </section>}
    {state === 'review' && (may.run ? <Review job={job} started={setJob} /> : <section class="settings-card">
      <p role="alert">The file is not on the server any more. Uploads are not part of a backup. Throw this import away and choose the file again.</p>
    </section>)}
    {(state === 'done' || state === 'undone' || (stopped && job.started_at !== null)) && <Outcome key={state} job={job} siteId={siteId} changed={setJob} />}
    <div class="settings-actions import-end">
      {may.cancel && <Button disabled={busy} onClick={() => ask('cancel')}>Stop</Button>}
      {may.undo && can('delete') && <Button disabled={busy} onClick={() => ask('undo')}>Take this import back…</Button>}
      {may.delete && <Button variant="ghost" disabled={busy} onClick={() => ask('delete')}>{job.started_at === null ? 'Throw this file away' : 'Remove from this list'}</Button>}
    </div>
    {asking === 'cancel' && <Ask title={state === 'undoing' ? 'Stop taking it back?' : 'Stop the import?'} yes="Stop" busy={busy}
      act={() => void act(() => cancelJob(id))} close={() => ask('')}>
      <p>What is done until now stays. You can go on later{state === 'undoing' ? '' : ', or take it back'}.</p>
    </Ask>}
    {asking === 'undo' && <Ask title="Take this import back?" yes="Take it back" danger busy={busy} act={() => void undo()} close={() => ask('')}>
      <p>Everything this import made is deleted: collections, entries, pages, the menu, old addresses, and files nothing else uses. It is not moved to the trash. What was on the site before is as it was.</p>
      <p>When somebody has worked with imported content since, nothing is deleted and you see what it is about.</p>
    </Ask>}
    {asking === 'delete' && <Ask title={job.started_at === null ? 'Throw this file away?' : 'Remove from this list?'} yes={job.started_at === null ? 'Throw away' : 'Remove'} danger busy={busy}
      act={() => void remove()} close={() => ask('')}>
      <p>{job.started_at === null ? 'Nothing was imported from it yet. To import it later, upload it again.'
        : `What it made stays on the site (${count(job.progress.reduce((n, p) => n + (p.step === 'item' || p.step === 'page' ? p.done : 0), 0), 'entry or page', 'entries and pages')}). You can no longer take it back as a whole, and its report is gone.`}</p>
    </Ask>}
    {blocked && <Blocked found={blocked} close={() => block(undefined)} />}
  </section>;
}
