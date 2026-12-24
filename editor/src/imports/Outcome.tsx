import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button } from '../ui/controls';
import { follow } from '../ui/route';
import { getEntries, getReport, type Entry, type Job, type Report, type Step } from './api';
import { count, linkTo, listOf, ONE, results, STEPS } from './logic';
import { NextSteps } from './NextSteps';
import { Differences, Fold } from './parts';

const DRAFTS = {
  permission: 'Everything came in as drafts, because you may not publish. Ask somebody who can.',
  approval: 'Everything came in as drafts, because this site asks for approval before something goes online.',
  choice: 'Everything came in as drafts, as you chose.',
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
  if (error && !list.length) return <p role="alert">{error} <Button onClick={() => void load(0)}>Try again</Button></p>;
  if (total === 0) return null;
  const all = <>
    {!total && !error && <p role="status">Loading…</p>}
    <ul class="import-list import-remarks">{list.map((entry) => {
      const href = linkTo(entry.step, entry.id);
      const name = entry.title || entry.source;
      return <li key={entry.seq}>
        <span>{href ? <a href={href}>{name}</a> : name} {!failed && <i>{ONE[entry.step]}</i>}</span>
        {entry.detail && <small>{entry.detail}</small>}
      </li>;
    })}</ul>
    {error && <p role="alert">{error}</p>}
    {next !== null && list.length > 0 && <div class="settings-actions"><Button disabled={busy} onClick={() => void load(next)}>{busy ? 'Loading…' : 'Show more'}</Button></div>}
  </>;
  if (failed) return all;
  return <section class="settings-section">
    <h2>{job.state === 'undone' ? 'What stayed' : 'Worth a look'}</h2>
    {all}
  </section>;
}

/** One line for each kind of thing. A site that is gone leaves many files behind. */
function Failed({ job }: { job: Job }) {
  const steps = job.progress.filter((p) => p.failed);
  if (!steps.length) return null;
  return <section class="settings-section">
    <h2>What could not be imported</h2>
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
  const about: Partial<Record<Entry['step'], string>> = { page: 'Page', home: 'Start page', list: 'Page with the list', collection: 'Entries', template: 'Layout of each page' };
  return <section class="settings-section">
    <h2>What was made</h2>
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
  if (job.state === 'undone') {
    return <>
      <section class="settings-card"><h2>This import was taken back</h2><p>What it had made is gone. The export itself is not on the server any more, so upload it again to import it another time.</p></section>
      <Remarks job={job} />
    </>;
  }
  return <>
    {done && <section class="settings-card">
      <h2>{failed ? `Imported, except for ${count(failed, 'thing')}` : 'Everything is here'}</h2>
      <ul class="import-results">{results(job).map((line) => <li key={line}>{line}</li>)}</ul>
      {report?.drafts_because ? <p>{DRAFTS[report.drafts_because]}</p>
        : online > 0 && !silent && <p>{!job.next || job.next.hidden.length + job.next.drafts === 0 ? 'What was public before is online here now.'
          : 'Visitors do not find everything yet that was public before. The next steps say why.'}</p>}
      {silent && <p>{count(silent.count, 'entry', 'entries')} came in as drafts, because the file does not say what was public. Days of publication stay when you publish them.</p>}
      {untitled && <p>{count(untitled.count, 'entry has', 'entries have')} no title in the file and came in as {untitled.count === 1 ? 'a draft' : 'drafts'}: {listOf([...untitled.items.slice(0, 5).map((one) => one.title), ...(untitled.count > 5 ? [`${(untitled.count - 5).toLocaleString()} more`] : [])])}.</p>}
      {report && report.unused_files > 0 && <p>{count(report.unused_files, 'file')} of the old library stayed there, because nothing you imported shows {report.unused_files === 1 ? 'it' : 'them'}.</p>}
    </section>}
    {done && report && <NextSteps job={job} report={report} siteId={siteId} changed={changed} />}
    {done && <Made job={job} />}
    <Failed job={job} />
    {/* Until then they tell what is planned, with links to what is not there yet. */}
    {done && <Remarks job={job} />}
    {error && <p role="alert">{error} <Button onClick={() => again((n) => n + 1)}>Try again</Button></p>}
    {report && report.notes.length + report.links.broken + report.lost.length + report.comments.total + report.menus.length > 0 && <section class="settings-section">
      <h2>What did not come along as it was</h2>
      <Differences notes={report.notes} links={report.links} comments={report.comments} menus={report.menus}
        lost={{ total: report.lost.length, list: report.lost }} />
    </section>}
  </>;
}
