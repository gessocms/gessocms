import { useEffect, useState } from 'preact/hooks';
import type { FunctionComponent } from 'preact';
import { messageOf } from '../api/message';
import { collectionsChanged } from '../collections/changed';
import { deskChanged } from '../pages/deskChanged';
import { viewUrl } from '../pages/views';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { follow, go } from '../ui/route';
import { cancelJob, getJob, resumeJob, resumeUndo, undoJob, UndoBlocked, type Job } from './api';
import { count, isActive, linkTo, overall, settled, STEPS } from './logic';
import { Outcome } from './Outcome';
import { Ask, Discard, State } from './parts';
import type { Review } from './Review';
import { LoadError, Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import { Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { t } from '../words';

const START = '?tab=Import';
const WHY: Record<string, string> = {
  edited: t('imports.JobView.changed_since_the_import'),
  published: t('imports.JobView.published_by_hand'),
  discussed: t('imports.JobView.has_comments_or_a_review'),
  added: t('imports.JobView.added_to_an_imported_collection'),
  value: t('imports.JobView.has_a_value_in_an'),
  refers: t('imports.JobView.refers_to_imported_content'),
  said: t('imports.JobView.said_for_many'),
  offered: t('imports.JobView.offered_since'),
  rules: t('imports.JobView.rules_since'),
};

type Props<T> = T extends FunctionComponent<infer P> ? P : never;

/** Everything a person decides before an import has a file of its own, which most visits to this screen do not need. */
function Decide(props: Props<typeof Review>) {
  const [View, show] = useState<typeof Review>();
  const [failed, fail] = useState(false);
  const [round, again] = useState(0);
  useEffect(() => {
    const url = './importReview.js';
    fail(false);
    (import.meta.env.DEV ? import('./Review') : import(/* @vite-ignore */ url) as Promise<typeof import('./Review')>).then(
      (module) => show(() => module.Review),
      () => fail(true),
    );
  }, [round]);
  if (failed) return <LoadError retry={() => again((n) => n + 1)}>{t('imports.JobView.the_plan_could_not_be')}</LoadError>;
  return View ? <View {...props} /> : <Skeleton label={t('imports.JobView.working_out_what_will_be')} />;
}

function Blocked({ found, close }: { found: UndoBlocked; close: () => void }) {
  return <Dialog title={t('imports.JobView.this_import_stays_for_now')} class="import-dialog" onDismiss={close}>
    <p>{t('imports.JobView.move_what_you_do_not', { message: found.message })}</p>
    <ul class="import-list">{found.blockers.map((b) => <li key={b.kind + b.id + b.reason}>
      {b.kind === 'item' || b.kind === 'page' || b.kind === 'item_template'
        ? <a href={linkTo(b.kind, b.id)}>{b.title || t('imports.JobView.untitled')}</a>
        : b.reason === 'said' ? <a href={viewUrl('changes')} onClick={follow}>{b.title}</a> : b.reason === 'rules' ? <a href={viewUrl('')} onClick={follow}>{b.title}</a> : <span>{b.title}</span>}
      <small>{WHY[b.reason]}{b.trashed ? t('imports.JobView.in_the_trash') : ''}</small>
    </li>)}</ul>
    {found.total > found.blockers.length && <p>{t('imports.JobView.and_more', { value: (found.total - found.blockers.length).toLocaleString() })}</p>}
  </Dialog>;
}

function Working({ job }: { job: Job }) {
  if (job.state === 'reading') {
    return <section class="settings-card" aria-busy="true">
      <progress aria-label={t('imports.JobView.reading_the_file')} />
      <p role="status">{job.is_feed ? t('imports.JobView.fetching_the_feed_and_looking') : t('imports.JobView.looking_through_the_file')} {t('imports.JobView.large_sites_take_a_minute')}</p>
    </section>;
  }
  const { part, step } = overall(job);
  const undoing = job.state === 'undoing';
  return <section class="settings-card">
    <div class="import-now"><b role="status">{step}</b><span>{Math.floor(part * 100)}%</span></div>
    <progress max={1} value={part} aria-label={undoing ? t('imports.JobView.taking_back') : t('imports.JobView.import')} />
    <Steps job={job} />
    <p>{t('imports.JobView.you_can_close_this_page')}</p>
  </section>;
}

function Steps({ job }: { job: Job }) {
  const undoing = job.is_undo;
  return <dl class="import-steps">{job.progress.filter((p) => p.step !== 'front').map((p) => <div key={p.step}>
    <dt>{STEPS[p.step]}</dt>
    <dd>{t('imports.JobView.of', { p: settled(p, undoing).toLocaleString(), total: p.total.toLocaleString() })}</dd>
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
  // What it made, or took away again, has its place in the menu: collections, and messages once there is a form.
  const active = !!job && isActive(job);
  useEffect(() => (active ? () => { collectionsChanged(); deskChanged(); } : undefined), [active]);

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
  const takeBack = (how: typeof undoJob) => act(async () => (await withApproval('delete', { siteId, kind: 'import.undo', targetId: id, change: {} }, (headers) => how(id, headers)))?.value);

  const back = { label: t('pages.settingsTabs.import'), href: START, onClick: follow };
  if (!job) {
    return <Screen form back={back}>
      {lost ? <LoadError retry={() => again((n) => n + 1)}>{t('imports.JobView.failed')}</LoadError> : <Skeleton label={t('imports.JobView.opening_the_import')} />}
    </Screen>;
  }
  const { can: may, state } = job;
  const stopped = state === 'cancelled' || state === 'failed';
  return <Screen form class="settings-screen import" back={back} title={job.source}>
      <p class="import-about"><State job={job} />{job.format && <span>{job.format}</span>}
        <span>{readable(job.created_at)}{job.by && t('imports.JobView.by', { by: job.by })}</span></p>
    {lost && <Problem>{t('imports.JobView.trying_again', { lost })}</Problem>}
    {error && <Problem>{error}</Problem>}
    {isActive(job) && <Working job={job} />}
    {stopped && <section class="settings-card">
      {job.problem ? <Problem>{job.problem}</Problem>
        : <p>{job.is_undo ? t('imports.JobView.you_stopped_before_everything_was') : t('imports.JobView.you_stopped_this_import_what')}</p>}
      {job.started_at !== null && <Steps job={job} />}
      <div class="settings-actions">
        {may.resume && <Button variant="primary" disabled={busy} onClick={() => void (job.is_undo ? takeBack(resumeUndo) : act(() => resumeJob(id)))}>{job.started_at === null ? t('imports.JobView.try_again') : t('imports.JobView.go_on')}</Button>}
        {may.skip_missing && <Button disabled={busy} onClick={() => void act(() => resumeJob(id, true))}>{t('imports.JobView.go_on_without_the_missing')}</Button>}
      </div>
      {may.skip_missing && <p>{t('imports.JobView.what_is_missing_then_is')}</p>}
    </section>}
    {state === 'review' && (may.run ? <Decide job={job} started={setJob} /> : <section class="settings-card">
      <Problem>{t('imports.JobView.the_file_is_not_on')}</Problem>
    </section>)}
    {(state === 'done' || state === 'undone' || (stopped && job.started_at !== null)) && <Outcome key={state} job={job} siteId={siteId} changed={setJob} />}
    <div class="settings-actions import-end">
      {may.cancel && <Button disabled={busy} onClick={() => ask('cancel')}>{t('imports.JobView.stop')}</Button>}
      {may.undo && <Button disabled={busy} onClick={() => ask('undo')}>{t('imports.JobView.take_this_import_back')}</Button>}
      {may.delete && <Button variant="ghost" disabled={busy} onClick={() => ask('delete')}>{job.started_at === null ? t('imports.JobView.throw_this_file_away') : t('imports.JobView.remove_from_this_list')}</Button>}
    </div>
    {asking === 'cancel' && <Ask title={state === 'undoing' ? t('imports.JobView.stop_taking_it_back') : t('imports.JobView.stop_the_import')} yes={t('imports.JobView.stop')} busy={busy}
      act={() => void act(() => cancelJob(id))} close={() => ask('')}>
      <p>{t('imports.JobView.what_is_done_until_now', { value: state === 'undoing' ? '' : t('imports.JobView.or_take_it_back') })}</p>
    </Ask>}
    {asking === 'undo' && <Ask title={t('imports.JobView.take_this_import_back_2')} yes={t('imports.JobView.take_it_back')} danger busy={busy} act={() => void takeBack(undoJob)} close={() => ask('')}>
      <p>{t('imports.JobView.everything_this_import_made_is')}</p>
      <p>{t('imports.JobView.when_somebody_has_worked_with')}</p>
    </Ask>}
    {asking === 'delete' && <Discard job={job} gone={() => go(START)} close={() => ask('')}
      made={count(job.progress.reduce((n, p) => n + (p.step === 'item' || p.step === 'page' ? p.done : 0), 0), t('imports.JobView.entry_or_page'), t('imports.JobView.entries_and_pages'))} />}
    {blocked && <Blocked found={blocked} close={() => block(undefined)} />}
  </Screen>;
}
