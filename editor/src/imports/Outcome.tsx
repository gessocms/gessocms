import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button } from '../ui/controls';
import { follow } from '../ui/route';
import { getEntries, getReport, type Entry, type Job, type Report, type Step } from './api';
import { count, linkTo, listOf, ONE, results, STEPS } from './logic';
import { NextSteps } from './NextSteps';
import { Differences, Fold } from './parts';
import { Pages } from './Pages';
import { Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

const DRAFTS = {
  permission: t('imports.Outcome.everything_came_in_as_drafts'),
  approval: t('imports.Outcome.everything_came_in_as_drafts_2'),
  choice: t('imports.Outcome.everything_came_in_as_drafts_3'),
};

/** Entries with what there is to say about them, a page of them at a time: what failed in a step, or what went differently. */
function Remarks({ job, failed }: { job: Job; failed?: Step }) {
  const [list, setList] = useState<Entry[]>([]);
  const [next, setNext] = useState<number | null>(0);
  const [total, setTotal] = useState<number>();
  const [error, fail] = useState('');
  const [busy, wait] = useState(false);
  async function load(after: number) {
    wait(true);
    fail('');
    try {
      const page = await getEntries(job.id, failed ? { step: failed, outcome: 'failed', after } : { detail: true, after });
      setList((all) => (after ? [...all, ...page.entries] : page.entries));
      setNext(page.next);
      if (!after) setTotal(page.total);
    } catch (cause) {
      fail(messageOf(cause));
    }
    wait(false);
  }
  useEffect(() => void load(0), []);
  if (error && !list.length) return <Problem retry={() => void load(0)}>{error}</Problem>;
  if (total === 0) return null;
  const all = <>
    {!total && !error && <Skeleton label={t('imports.Outcome.loading')} />}
    <ul class="import-list import-remarks">{list.map((entry) => {
      const href = linkTo(entry.step, entry.id);
      const name = entry.title || entry.source;
      return <li key={entry.seq}>
        <span>{href ? <a href={href}>{name}</a> : name} {!failed && <i>{ONE[entry.step]}</i>}</span>
        {entry.detail && <small>{entry.detail}</small>}
      </li>;
    })}</ul>
    {error && <Problem>{error}</Problem>}
    {next !== null && list.length > 0 && <div class="settings-actions"><Button disabled={busy} onClick={() => void load(next)}>{busy ? t('imports.Outcome.loading') : t('imports.Outcome.show_more')}</Button></div>}
  </>;
  if (failed) return all;
  return <section class="settings-section">
    <h2>{job.state === 'undone' ? t('imports.Outcome.what_stayed') : t('imports.Outcome.worth_a_look')}</h2>
    {all}
  </section>;
}

/** One line for each kind of thing. A site that is gone leaves many files behind. */
function Failed({ job }: { job: Job }) {
  const steps = job.progress.filter((p) => p.failed);
  if (!steps.length) return null;
  return <section class="settings-section">
    <h2>{t('imports.Outcome.what_could_not_be_imported')}</h2>
    {steps.map((p) => <Fold key={p.step} title={p.failed === 1 ? `1 ${ONE[p.step].toLowerCase()}` : `${STEPS[p.step]}: ${p.failed.toLocaleString()}`}
      open={p.step !== 'file'}><Remarks job={job} failed={p.step} /></Fold>)}
  </section>;
}

/** Where to go from here: collections, lists, layouts and the start page, or some pages when there is nothing else. */
function Made({ job }: { job: Job }) {
  const [made, setMade] = useState<Entry[]>([]);
  useEffect(() => {
    const controller = new AbortController();
    const has = (step: Entry['step']) => job.progress.some((p) => p.step === step && p.done + p.reused > 0);
    const steps: Entry['step'][] = has('collection') ? (['home', 'list', 'collection', 'template'] as const).filter(has) : ['page'];
    void Promise.all(steps.map((step) => getEntries(job.id, { step }, controller.signal))).then(
      (found) => setMade(found.flatMap((page) => page.entries.filter((entry) => entry.id).slice(0, page.entries[0]?.step === 'page' ? 6 : undefined))),
      // The results above stand without these links.
      () => {},
    );
    return () => controller.abort();
  }, [job.id]);
  if (!made.length) return null;
  const about: Partial<Record<Entry['step'], string>> = { page: t('imports.Outcome.page'), home: t('imports.Outcome.start_page'), list: t('imports.Outcome.page_with_the_list'), collection: t('imports.Outcome.entries'), template: t('imports.Outcome.layout_of_each_page') };
  return <section class="settings-section">
    <h2>{t('imports.Outcome.what_was_made')}</h2>
    <ul class="import-made">{made.map((entry) => <li key={entry.seq}>
      {entry.step === 'collection' ? <a href={'?collection=' + encodeURIComponent(entry.id!)} onClick={follow}>{entry.title}</a> : <a href={linkTo(entry.step, entry.id)}>{entry.title}</a>}
      <small>{about[entry.step]}</small>
    </li>)}</ul>
  </section>;
}

/** What an import came to: numbers, links, and everything that is not as it was. */
export function Outcome({ job, siteId, changed }: { job: Job; siteId: string; changed: (job: Job) => void }) {
  const [report, setReport] = useState<Report>();
  const [error, fail] = useState('');
  const [round, again] = useState(0);
  const done = job.state === 'done';
  useEffect(() => {
    if (!done) return;
    const controller = new AbortController();
    fail('');
    getReport(job.id, controller.signal).then(setReport, (cause) => { if (!controller.signal.aborted) fail(messageOf(cause)); });
    return () => controller.abort();
  }, [job.id, done, round]);
  const failed = job.progress.reduce((n, p) => n + p.failed, 0);
  const online = job.progress.reduce((n, p) => n + p.published, 0);
  const silent = report?.drafts_because ? undefined : report?.notes.find((note) => note.kind === 'visibility' && note.name === 'draft');
  const untitled = report?.notes.find((note) => note.kind === 'visibility' && note.name === 'untitled');
  // Lines that are missing are shown with their page.
  const notes = report?.notes.filter((note) => note.kind !== 'words') ?? [];
  const differs = !!report && notes.length + report.links.broken + report.lost.length + report.comments.total + report.menus.length + report.unused_files > 0;
  if (job.state === 'undone') {
    return <>
      <section class="settings-card"><h2>{t('imports.Outcome.this_import_was_taken_back')}</h2><p>{t('imports.Outcome.what_it_had_made_is')}</p></section>
      <Remarks job={job} />
    </>;
  }
  return <>
    {done && <section class="settings-card">
      <h2>{failed ? t('imports.Outcome.imported_except_for', { failed: count(failed, t('imports.Outcome.thing'), t('imports.Outcome.things')) })
        : !report ? t('imports.Outcome.the_import_is_finished') : differs ? t('imports.Outcome.finished_with_differences') : t('imports.Outcome.everything_is_here')}</h2>
      <ul class="import-results">{results(job, report).map((line) => <li key={line}>{line}</li>)}</ul>
      {report?.drafts_because ? <p>{DRAFTS[report.drafts_because]}</p>
        : online > 0 && !silent && <p>{!job.next || job.next.hidden.length + job.next.drafts === 0 ? t('imports.Outcome.what_was_public_before_is')
          : t('imports.Outcome.visitors_do_not_find_everything')}</p>}
      {silent && <p>{t('imports.Outcome.came_in_as_drafts_because', { count: count(silent.count, t('imports.Outcome.entry'), t('imports.Outcome.entries_2')) })}</p>}
      {untitled && <p>{t('imports.Outcome.no_title_in_the_file', { count: count(untitled.count, t('imports.Outcome.entry_has'), t('imports.Outcome.entries_have')), value: untitled.count === 1 ? t('imports.Outcome.a_draft') : t('imports.Outcome.drafts'), value2: listOf([...untitled.items.slice(0, 5).map((one) => one.title), ...(untitled.count > 5 ? [t('imports.Outcome.more', { value: (untitled.count - 5).toLocaleString() })] : [])]) })}</p>}
      {report && report.unused_files > 0 && <p>{t('imports.Outcome.of_the_old_library_stayed', { unused_files: count(report.unused_files, t('imports.Outcome.file'), t('imports.Outcome.files')), value: report.unused_files === 1 ? t('imports.Outcome.it') : t('imports.Outcome.them') })}</p>}
    </section>}
    {done && report && <NextSteps job={job} report={report} siteId={siteId} changed={changed} />}
    {done && <Made job={job} />}
    <Failed job={job} />
    {/* Until then they tell what is planned, with links to what is not there yet. */}
    {done && <Remarks job={job} />}
    {done && !!report?.pages?.length && <Pages job={job} pages={report.pages} />}
    {error && <Problem retry={() => again((n) => n + 1)}>{error}</Problem>}
    {report && differs && <section class="settings-section">
      <h2>{t('imports.Outcome.what_did_not_come_along')}</h2>
      <Differences notes={notes} links={report.links} comments={report.comments} menus={report.menus}
        lost={{ total: report.lost.length, list: report.lost }} />
    </section>}
  </>;
}
