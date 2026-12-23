import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Input, Select, Table } from '../ui/controls';
import { choose, getPlan, runJob, type Choices, type Job, type Plan, type PlannedCollection, type Sample } from './api';
import {
  count, fieldTargetOf, found, kindOf, listOf, targetOf, toggled, withCollection, withField,
} from './logic';
import { Differences, Fold, More } from './parts';

type Change = (next: Choices) => void;

function Check({ on, change, disabled, children }: { on: boolean; change: (on: boolean) => void; disabled?: boolean; children: ComponentChildren }) {
  return <label class="check">
    <input type="checkbox" checked={on} disabled={disabled} onChange={(event) => change(event.currentTarget.checked)} />
    <span>{children}</span>
  </label>;
}

/** One of a few, each with a sentence about what it means. */
function Radios<T extends string>({ name, legend, value, change, options }: {
  name: string; legend: string; value: T; change: (value: T) => void; options: [T, string, string][];
}) {
  return <fieldset class="import-radios">
    <legend class="sr-only">{legend}</legend>
    {options.map(([id, label, help]) => <label key={id}>
      <input type="radio" name={name} checked={value === id} onChange={() => change(id)} />
      <span><b>{label}</b><small>{help}</small></span>
    </label>)}
  </fieldset>;
}

const FATE: Record<string, string> = { rename: 'gets a free address', reuse: 'is here already', skip: 'left out' };

const Samples = ({ list, total }: { list: Sample[]; total: number }) => <>
  <ul class="import-list">{list.map((one, i) => <li key={i}>
    <span>{one.title || 'Untitled'}</span>
    <small>{[one.address, one.status === 'published' ? '' : 'not public', FATE[one.action]].filter(Boolean).join(' · ')}</small>
  </li>)}</ul>
  <More total={total} shown={list.length} />
</>;

function Collection({ of: c, plan, choices, change }: { of: PlannedCollection; plan: Plan; choices: Choices; change: Change }) {
  const target = targetOf(c);
  const into = target.startsWith('to:') ? plan.site_collections.find((s) => s.key === target.slice(3)) : undefined;
  const [route, setRoute] = useState(c.route ?? '');
  useEffect(() => setRoute(c.route ?? ''), [c.route]);
  const { counts } = c;
  const about = [
    count(counts.total, 'entry', 'entries'),
    counts.public && `${counts.public.toLocaleString()} public`,
    counts.renamed && `${counts.renamed.toLocaleString()} with a new address`,
    counts.reused && `${counts.reused.toLocaleString()} here already`,
    counts.skipped && target !== 'skip' && `${counts.skipped.toLocaleString()} left out`,
  ].filter(Boolean).join(' · ');
  const id = 'import-' + c.source;
  return <section class="settings-card import-collection" aria-labelledby={id}>
    <div class="settings-row">
      <div><h3 id={id}>{c.name}</h3><p>{about}</p></div>
      <label><span class="sr-only">Where {c.name} go</span>
        <Select value={target} onChange={(event) => change(withCollection(choices, c.source, event.currentTarget.value, c.route ?? c.source))}>
          <option value="new">Make a new collection</option>
          {plan.site_collections.map((s) => <option key={s.key} value={`to:${s.key}`}>Add to {s.name}</option>)}
          <option value="skip">Leave out</option>
        </Select>
      </label>
    </div>
    {target === 'new' && <label class="import-route">Address of each entry
      <span><span aria-hidden="true">/</span>
        <Input class="plain" type="text" value={route} maxLength={120} placeholder="none" aria-describedby={id + '-route'} autoCapitalize="off" spellcheck={false}
          onInput={(event) => setRoute(event.currentTarget.value)}
          onChange={(event) => change(withCollection(choices, c.source, 'new', event.currentTarget.value.replace(/^\/+|\/+$/g, '')))} />
        <span aria-hidden="true">{route ? '/…/' : ''}</span></span>
      <small id={id + '-route'}>{c.route ? '' : 'Empty: the entries get no pages of their own and only show up in lists. '}Every entry gets a page below this address.</small>
    </label>}
    {into && c.missing_required.length > 0 && <p role="alert">{into.name} asks for {listOf(c.missing_required)}, which this export does not have. The entries come in as drafts until you fill that in.</p>}
    {target !== 'skip' && <>
      <Fold title="Fields">
        <Table caption={'Fields of ' + c.name} class="import-fields">
          <thead><tr><th scope="col">In the export</th><th scope="col">Example</th><th scope="col">Goes to</th></tr></thead>
          <tbody>{c.fields.map((f) => <tr key={f.source}>
            <th scope="row">{f.name}<small>{kindOf(f.kind)}, in {f.filled.toLocaleString()} of {counts.total.toLocaleString()}</small></th>
            <td data-label="Example">{f.sample || <span class="import-none">empty</span>}</td>
            <td data-label="Goes to"><Select aria-label={`Where ${f.name} goes`} value={fieldTargetOf(f)}
              onChange={(event) => change(withField(choices, c.source, f.source, event.currentTarget.value))}>
              <option value="new">New field</option>
              {f.options.map((key) => <option key={key} value={`to:${key}`}>{into?.fields.find((o) => o.key === key)?.name ?? key}</option>)}
              <option value="skip">Leave out</option>
            </Select></td>
          </tr>)}</tbody>
        </Table>
      </Fold>
      <Fold title="Entries"><Samples list={c.samples} total={counts.total} /></Fold>
    </>}
  </section>;
}

function WhatGoesLive({ plan, choices, change }: { plan: Plan; choices: Choices; change: Change }) {
  if (!plan.publish.allowed) {
    return <p>{plan.publish.reason === 'approval'
      ? 'This site asks for approval before something goes online. So everything comes in as drafts, and you can send them for review.'
      : 'You may not publish, so everything comes in as drafts.'}</p>;
  }
  const n = plan.collections.reduce((sum, c) => sum + c.counts.public, plan.pages.counts.public);
  return <Radios name="import-publish" legend="What goes online" value={choices.publish} change={(publish) => change({ ...choices, publish })} options={[
    ['as_before', 'Publish what was public', `${count(n, 'entry or page goes', 'entries and pages go')} online when the import is done. Drafts and private ones stay drafts.`],
    ['drafts', 'Bring everything in as drafts', 'Nothing changes for visitors. You publish when you have looked at it.'],
  ]} />;
}

export function Review({ job, started }: { job: Job; started: (job: Job) => void }) {
  const [plan, setPlan] = useState<Plan>();
  const [choices, setChoices] = useState<Choices>();
  const [error, fail] = useState('');
  const [busy, wait] = useState(false);
  const [starting, start] = useState(false);
  const [round, again] = useState(0);
  // One change is sent at a time, and only the newest of those that wait. The
  // server has to end up with what is on screen.
  const wanted = useRef<Choices | undefined>(undefined);
  const sending = useRef(false);
  useEffect(() => {
    const controller = new AbortController();
    fail('');
    getPlan(job.id, controller.signal).then(
      (next) => { setPlan(next); setChoices(next.choices); },
      (cause) => { if (!controller.signal.aborted) fail(messageOf(cause)); },
    );
    return () => controller.abort();
  }, [job.id, round]);

  async function change(next: Choices) {
    setChoices(next);
    wanted.current = next;
    if (sending.current) return;
    sending.current = true;
    wait(true);
    fail('');
    let last = plan;
    try {
      while (wanted.current) {
        const send = wanted.current;
        wanted.current = undefined;
        last = await choose(job.id, send);
      }
    } catch (cause) {
      wanted.current = undefined;
      fail(messageOf(cause));
      last = await getPlan(job.id).catch(() => last);
    }
    sending.current = false;
    wait(false);
    if (last) {
      setPlan(last);
      setChoices(last.choices);
    }
  }
  async function run() {
    start(true);
    fail('');
    try {
      started(await runJob(job.id));
      scrollTo(0, 0);
    } catch (cause) {
      fail(messageOf(cause));
      start(false);
    }
  }

  if (!plan || !choices) {
    return error ? <p role="alert">{error} <Button onClick={() => again((n) => n + 1)}>Try again</Button></p>
      : <p role="status">Working out what will be made…</p>;
  }
  const { pages, files, people, conflicts, redirects } = plan;
  const { layouts } = choices;
  const differences = plan.notes.length + plan.links.broken + plan.lost.total + plan.comments.total + plan.menus.length;
  const listed = plan.collections.filter((c) => c.route && targetOf(c) === 'new');
  const hosts = files.hosts.filter((h) => h.name);
  return <>
    <section class="import-found">
      <h2>{plan.site.title ? `What is in “${plan.site.title}”` : 'What is in this file'}</h2>
      <p>{found(plan)}. Nothing has changed on your site yet.</p>
    </section>
    <section class="settings-section">
      <h2>What visitors see</h2>
      <WhatGoesLive plan={plan} choices={choices} change={change} />
      {plan.can_start && plan.site_front !== null && <Check on={choices.start_page} change={(start_page) => void change({ ...choices, start_page })}>
        {plan.home !== null || choices.start_page ? 'Use the start page of the import as the home page.' : 'Make the import the home page.'} {plan.site_front ? `“${plan.site_front}”` : 'The one you have'} stays, under another address.
      </Check>}
    </section>
    {plan.collections.length > 0 && <section class="settings-section">
      <h2>Collections</h2>
      {plan.collections.map((c) => <Collection key={c.source} of={c} plan={plan} choices={choices} change={change} />)}
      {(listed.length > 0 || !layouts) && <Check on={layouts} change={(on) => void change({ ...choices, layouts: on })}>
        Make a layout for the page of an entry, and a page that lists them{listed.length > 0 && layouts ? `: ${listOf(listed.map((c) => `/${c.route}/`))}` : ''}. You can design them afterwards.
      </Check>}
    </section>}
    {pages.counts.total > 0 && <section class="settings-section">
      <h2>Pages</h2>
      <Check on={choices.pages} change={(on) => void change({ ...choices, pages: on })}>Import {count(pages.counts.total, 'page')}</Check>
      {choices.pages && <Fold title="Pages and their addresses"><Samples list={pages.list} total={pages.counts.total} /></Fold>}
    </section>}
    {(conflicts.total > 0 || choices.on_conflict === 'skip') && <section class="settings-section">
      <h2>Addresses in use</h2>
      <p>{count(conflicts.total, 'address', 'addresses')} of the import {conflicts.total === 1 ? 'is' : 'are'} taken already.</p>
      <Radios name="import-conflict" legend="Addresses in use" value={choices.on_conflict} change={(on_conflict) => void change({ ...choices, on_conflict })} options={[
        ['rename', 'Import them under a free address', 'Their old addresses lead there.'],
        ['skip', 'Leave them out', 'What is on your site stays, and answers at the old address.'],
      ]} />
      {conflicts.total > 0 && <Fold title="Which ones">
        <ul class="import-list">{conflicts.list.map((c, i) => <li key={i}>
          <span>{c.origin.title || 'Untitled'}</span><small>{c.wanted} {c.given === null ? 'is left out' : `becomes ${c.given}`}</small>
        </li>)}</ul>
        <More total={conflicts.total} shown={conflicts.list.length} />
      </Fold>}
    </section>}
    {(files.total > 0 || files.unused > 0) && <section class="settings-section">
      <h2>Pictures and files</h2>
      <p>{count(files.total, 'file')} {files.total === 1 ? 'goes' : 'go'} into your media library{files.download > 0 && `, ${files.download.toLocaleString()} of them from the web`}.
        {files.unused > 0 && ` ${count(files.unused, 'more file is', 'more files are')} in the old library, but nothing you import shows ${files.unused === 1 ? 'it' : 'them'}.`}</p>
      {hosts.length > 0 && <fieldset class="import-checks"><legend>Fetch files from</legend>
        {hosts.map((h) => <Check key={h.name} on={!choices.skip_hosts.includes(h.name)}
          change={(on) => void change({ ...choices, skip_hosts: toggled(choices.skip_hosts, h.name, !on) })}>{h.name} ({count(h.files, 'file')})</Check>)}
      </fieldset>}
    </section>}
    {people.length > 0 && <section class="settings-section">
      <h2>Writers</h2>
      <p>Their names come along. Choose who has an account here, so the entries belong to that person.</p>
      <ul class="import-people">{people.map((p) => <li key={p.slug}><label>
        <span>{p.name}<small>{count(p.items, 'entry', 'entries')}</small></span>
        <Select value={choices.people[p.slug] ?? ''} onChange={(event) => {
          const { [p.slug]: _, ...rest } = choices.people;
          const id = event.currentTarget.value;
          void change({ ...choices, people: id ? { ...rest, [p.slug]: id } : rest });
        }}>
          <option value="">Nobody here</option>
          {plan.members.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
        </Select>
      </label></li>)}</ul>
    </section>}
    {(redirects.total > 0 || !choices.redirects) && <section class="settings-section">
      <h2>Old addresses</h2>
      <Check on={choices.redirects} change={(on) => void change({ ...choices, redirects: on })}>
        Lead visitors from the old addresses to the new ones{redirects.total > 0 && ` (${redirects.total.toLocaleString()})`}
      </Check>
      {redirects.total > 0 && <Fold title="Which ones">
        <ul class="import-list">{redirects.list.map((r) => <li key={r.from}><code>{r.from}</code><small>→ /{r.to}{r.to && '/'}</small></li>)}</ul>
        <More total={redirects.total} shown={redirects.list.length} />
      </Fold>}
    </section>}
    {differences > 0 && <section class="settings-section">
      <h2>What does not come along as it was</h2>
      <Differences notes={plan.notes} lost={plan.lost} comments={plan.comments} menus={plan.menus}
        links={{ broken: plan.links.broken, list: plan.links.list.map((l) => ({ href: l.href, place: l.origin })) }} />
    </section>}
    <section class="settings-card import-start">
      {plan.problems.map((problem) => <p key={problem} role="alert">{problem}</p>)}
      {error && <p role="alert">{error}</p>}
      <div class="settings-actions">
        <Button variant="primary" disabled={busy || starting || plan.problems.length > 0} onClick={() => void run()}>{starting ? 'Starting…' : 'Start the import'}</Button>
        <span role="status">{busy ? 'Working it out again…'
          : `${count(plan.counts.items, 'entry', 'entries')} and ${count(plan.counts.pages, 'page')}. You can take it back afterwards.`}</span>
      </div>
    </section>
  </>;
}
