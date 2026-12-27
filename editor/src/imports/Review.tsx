import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Input, Select, Table } from '../ui/controls';
import { choose, getPlan, runJob, type Choices, type Job, type Plan, type PlannedCollection, type Sample } from './api';
import {
  count, fieldTargetOf, found, goesOnline, kindOf, listOf, listPages, staysBehind, targetOf, toggled, withCollection, withField, withKind,
} from './logic';
import { Check, Differences, Fold, More } from './parts';
import { Decisions, Forms, Locations, OldLook } from './Moved';
import { Problem } from '../ui/loaded';
import { shortDay } from '../ui/time';
import { t } from '../words';

type Change = (next: Choices) => void;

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

const FATE: Record<string, string> = { rename: t('imports.Review.gets_a_free_address'), reuse: t('imports.Review.is_here_already'), known: t('imports.Review.is_here_already'), skip: t('imports.Review.left_out') };

const Samples = ({ list, total }: { list: Sample[]; total: number }) => <>
  <ul class="import-list">{list.map((one, i) => <li key={i}>
    <span>{one.title || t('imports.Review.untitled')}</span>
    <small>{[one.address, one.status === 'published' ? '' : t('imports.Review.not_public'), FATE[one.action]].filter(Boolean).join(' · ')}</small>
  </li>)}</ul>
  <More total={total} shown={list.length} />
</>;

/** What people call a new collection, and one thing in it. */
function Names({ of: c, choices, change }: { of: PlannedCollection; choices: Choices; change: Change }) {
  const [typed, type] = useState<Partial<typeof chosen>>({});
  // Without one it gets the name that the file suggests.
  const chosen = choices.names[c.source] ?? { name: '', singular: '' };
  const input = (key: 'name' | 'singular', label: string) => <label>{label}
    <Input class="plain" type="text" value={typed[key] ?? (chosen[key] || c[key])} maxLength={80}
      onInput={(event) => type({ ...typed, [key]: event.currentTarget.value })}
      onChange={(event) => {
        change({ ...choices, names: { ...choices.names, [c.source]: { ...chosen, [key]: event.currentTarget.value.trim() } } });
        type({ ...typed, [key]: undefined });
      }} />
  </label>;
  return <div class="import-names">{input('name', t('imports.Review.name'))}{input('singular', t('imports.Review.name_of_one_entry'))}</div>;
}

function Collection({ of: c, plan, choices, change }: { of: PlannedCollection; plan: Plan; choices: Choices; change: Change }) {
  const target = targetOf(c);
  const into = target.startsWith('to:') ? plan.site_collections.find((s) => s.key === target.slice(3)) : undefined;
  const [route, setRoute] = useState(c.route ?? '');
  useEffect(() => setRoute(c.route ?? ''), [c.route]);
  const { counts } = c;
  const about = [
    count(counts.total, t('imports.Review.entry'), t('imports.Review.entries_2')),
    counts.public && t('imports.Review.public', { public: counts.public.toLocaleString() }),
    counts.renamed && t('imports.Review.with_a_new_address', { renamed: counts.renamed.toLocaleString() }),
    counts.reused + counts.known > 0 && t('imports.Review.here_already_2', { value: (counts.reused + counts.known).toLocaleString() }),
    counts.skipped && target !== 'skip' && t('imports.Review.left_out_2', { skipped: counts.skipped.toLocaleString() }),
  ].filter(Boolean).join(' · ');
  const id = 'import-' + c.source;
  return <section class="settings-card import-collection" aria-labelledby={id}>
    <div class="settings-row">
      <div><h3 id={id}>{c.name}</h3><p>{about}</p></div>
      <label><span class="sr-only">{t('imports.Review.where_go', { name: c.name })}</span>
        <Select value={target} onChange={(event) => change(withCollection(choices, c.source, event.currentTarget.value, c.route ?? c.source))}>
          <option value="new">{t('imports.Review.make_a_new_collection')}</option>
          {plan.site_collections.map((s) => <option key={s.key} value={`to:${s.key}`}>{t('imports.Review.add_to', { name: s.name })}</option>)}
          <option value="skip">{t('imports.Review.leave_out')}</option>
        </Select>
      </label>
    </div>
    {target === 'new' && <Names of={c} choices={choices} change={change} />}
    {target === 'new' && <label class="import-route">{t('imports.Review.address_of_each_entry')}
      <span><span aria-hidden="true">/</span>
        <Input class="plain" type="text" value={route} maxLength={120} placeholder={t('imports.Review.none')} aria-describedby={id + '-route'} autoCapitalize="off" spellcheck={false}
          onInput={(event) => setRoute(event.currentTarget.value)}
          onChange={(event) => change(withCollection(choices, c.source, 'new', event.currentTarget.value.replace(/^\/+|\/+$/g, '')))} />
        <span aria-hidden="true">{route ? '/…/' : ''}</span></span>
      <small id={id + '-route'}>{c.route ? '' : t('imports.Review.empty_the_entries_get_no')}{t('imports.Review.every_entry_gets_a_page')}</small>
    </label>}
    {into && c.missing_required.length > 0 && <Problem>{t('imports.Review.asks_for_which_this_export', { name: into.name, missing_required: listOf(c.missing_required) })}</Problem>}
    {target !== 'skip' && <>
      <Fold title={t('imports.Review.fields')}>
        <Table caption={t('imports.Review.fields_of') + c.name} class="import-fields">
          <thead><tr><th scope="col">{t('imports.Review.in_the_export')}</th><th scope="col">{t('imports.Review.example')}</th><th scope="col">{t('imports.Review.goes_to')}</th></tr></thead>
          <tbody>{c.fields.map((f) => <tr key={f.source}>
            <th scope="row">{f.name}<small>{t('imports.Review.in_of', { kind: kindOf(f.kind), filled: f.filled.toLocaleString(), total: counts.total.toLocaleString() })}</small></th>
            <td data-label={t('imports.Review.example')}>{f.sample || <span class="import-none">{t('imports.Review.empty')}</span>}</td>
            <td data-label={t('imports.Review.goes_to')}><span class="import-to"><Select aria-label={t('imports.Review.where_goes', { name: f.name })} value={fieldTargetOf(f)}
              onChange={(event) => change(withField(choices, c.source, f.source, event.currentTarget.value))}>
              <option value="new">{t('imports.Review.new_field')}</option>
              {f.can_date && <option value="published">{t('imports.Review.day_of_publication')}</option>}
              {f.options.map((key) => <option key={key} value={`to:${key}`}>{into?.fields.find((o) => o.key === key)?.name ?? key}</option>)}
              <option value="skip">{t('imports.Review.leave_out')}</option>
            </Select>
            {fieldTargetOf(f) === 'new' && f.kinds.length > 1 && <Select aria-label={t('imports.Review.type_of', { name: f.name })} value={f.kind}
              onChange={(event) => change(withKind(choices, c.source, f.source, event.currentTarget.value))}>
              {f.kinds.map((kind) => <option key={kind} value={kind}>{kindOf(kind)}</option>)}
            </Select>}</span>
            {f.misfits > 0 && <small>{t('imports.Review.not_fit_there_and_left', { misfits: count(f.misfits, t('imports.Review.value_does'), t('imports.Review.values_do')), value: f.misfits === 1 ? t('imports.Review.is') : t('imports.Review.are') })}</small>}</td>
          </tr>)}</tbody>
        </Table>
      </Fold>
      <Fold title={t('imports.Review.entries')}><Samples list={c.samples} total={counts.total} /></Fold>
    </>}
  </section>;
}

function WhatGoesLive({ plan, choices, change }: { plan: Plan; choices: Choices; change: Change }) {
  if (!plan.publish.allowed) {
    return <p>{plan.publish.reason === 'approval'
      ? t('imports.Review.this_site_asks_for_approval')
      : t('imports.Review.you_may_not_publish_so')}</p>;
  }
  const { all: n, groups } = goesOnline(plan);
  const silent = choices.publish === 'as_before' ? plan.collections.filter((c) => c.is_silent && c.target !== 'skip') : [];
  return <><Radios name="import-publish" legend={t('imports.Review.what_goes_online')} value={choices.publish} change={(publish) => change({ ...choices, publish })} options={[
    ['as_before', t('imports.Review.publish_what_was_public'), [
      n === groups && silent.length ? t('imports.Review.the_file_does_not_say') : '',
      n || !silent.length ? t('imports.Review.online_when_the_import_is', { n: count(n, t('imports.Review.entry_or_page_goes'), t('imports.Review.entries_and_pages_go')) }) : '',
      groups ? t('imports.Review.of_them_groups', { count: groups, number: groups.toLocaleString() }) : '',
    ].filter(Boolean).join(' ')],
    ['drafts', t('imports.Review.bring_everything_in_as_drafts'), t('imports.Review.nothing_changes_for_visitors_you')],
  ]} />
    {silent.map((c) => <Check key={c.source} on={choices.public.includes(c.source)}
      change={(on) => change({ ...choices, public: toggled(choices.public, c.source, on) })}>
      {t('imports.Review.the_entries_of_were_public', { name: c.name })}
    </Check>)}
  </>;
}

/** The menu the site gets, with what is around it. */
function MenuChoice({ menu, on, change }: { menu: Plan['menu']; on: boolean; change: (on: boolean) => void }) {
  if (!menu.links.length || (!menu.is_first && !menu.name)) return null;
  if (!menu.can) {
    return <p>{menu.reason === 'approval'
      ? t('imports.Review.this_site_asks_for_approval_2')
      : t('imports.Review.you_may_not_change_the')}</p>;
  }
  const old = menu.name ? t('imports.Review.the_menu_of_the_old', { name: menu.name }) : t('imports.Review.a_menu_that_leads_to');
  return <div class="import-menu">
    <Check on={on} change={change}>{menu.is_first
      ? t('imports.Review.set_up_a_header_with', { old })
      : t('imports.Review.replace_the_menu_of_this', { old })}</Check>
    {on && <ul aria-label={t('imports.Review.links_of_the_menu')}>{menu.links.map((link, i) => <li key={i} class={link.depth ? 'is-below' : ''}>{link.label}</li>)}</ul>}
    {on && menu.left_out.length > 0 && <small>{t('imports.Review.nowhere_on_this_site_so', { left_out: listOf(menu.left_out.slice(0, 8)), value: menu.left_out.length === 1 ? t('imports.Review.leads') : t('imports.Review.lead'), value2: menu.left_out.length === 1 ? t('imports.Review.it_is') : t('imports.Review.they_are') })}</small>}
  </div>;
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
    return error ? <Problem retry={() => again((n) => n + 1)}>{error}</Problem>
      : <p role="status">{t('imports.Review.working_out_what_will_be')}</p>;
  }
  const { pages, files, people, conflicts, redirects, known, aside } = plan;
  const { layouts } = choices;
  // Those are held beside the page once it is here.
  const notes = plan.notes.filter((note) => note.kind !== 'words');
  const differences = notes.length + plan.links.broken + plan.lost.total + plan.comments.total + plan.menus.length;
  const listed = plan.collections.filter((c) => c.route && targetOf(c) === 'new');
  const hosts = files.hosts.filter((h) => h.name);
  const behind = staysBehind(plan, job.format);
  const lists = listPages(plan);
  return <>
    <section class="import-found">
      <h2>{plan.site.title ? t('imports.Review.what_is_in', { title: plan.site.title }) : t('imports.Review.what_is_in_this_file')}</h2>
      <p>{t('imports.Review.nothing_has_changed_on_your', { plan: found(plan) })}</p>
    </section>
    {known && <section class="settings-section">
      <h2>{t('imports.Review.here_already')}</h2>
      <p>{t('imports.Review.of_this_export_came_in', { entries: count(known.entries, t('imports.Review.entry_or_page'), t('imports.Review.entries_and_pages')), value: shortDay(known.at) })}</p>
      <Radios name="import-known" legend={t('imports.Review.here_already')} value={choices.known} change={(next) => void change({ ...choices, known: next })} options={[
        ['skip', t('imports.Review.leave_them_out'), t('imports.Review.also_those_that_were_changed')],
        ['copy', t('imports.Review.import_them_once_more'), t('imports.Review.as_copies_with_addresses_that')],
      ]} />
    </section>}
    {behind.length > 0 && <section class="settings-card import-behind">
      <h2>{t('imports.Review.what_stays_at_the_old')}</h2>
      <ul>{behind.map((line) => <li key={line}>{line}</li>)}</ul>
    </section>}
    <section class="settings-section">
      <h2>{t('imports.Review.what_visitors_see')}</h2>
      <WhatGoesLive plan={plan} choices={choices} change={change} />
      {plan.scheduled > 0 && plan.publish.allowed && choices.publish === 'as_before' && <Check on={choices.schedule} change={(schedule) => void change({ ...choices, schedule })}>
        {t('imports.Review.publish_later_on_the_day', { scheduled: count(plan.scheduled, t('imports.Review.entry'), t('imports.Review.entries_2')) })}
      </Check>}
      {plan.can_start && plan.site_front !== null && <Check on={choices.start_page} change={(start_page) => void change({ ...choices, start_page })}>
        {plan.home !== null || choices.start_page ? t('imports.Review.use_the_start_page_of') : t('imports.Review.make_the_import_the_home')} {plan.site_front ? `“${plan.site_front}”` : t('imports.Review.the_one_you_have')} {t('imports.Review.moves_to_another_address_or')}
      </Check>}
      <OldLook look={plan.look} on={choices.look} change={(look) => void change({ ...choices, look })} />
      <MenuChoice menu={plan.menu} on={choices.menu} change={(menu) => void change({ ...choices, menu })} />
    </section>
    <Locations of={plan.locations} />
    <Decisions of={plan.decisions} change={(decisions) => void change({ ...choices, decisions: { ...choices.decisions, ...decisions } })} />
    {plan.collections.length > 0 && <section class="settings-section">
      <h2>{t('imports.Review.collections')}</h2>
      {plan.collections.map((c) => <Collection key={c.source} of={c} plan={plan} choices={choices} change={change} />)}
      {(listed.length > 0 || !layouts) && <Check on={layouts} change={(on) => void change({ ...choices, layouts: on })}>
        {t('imports.Review.make_a_layout_for_the', { value: lists ? t('imports.Review.and_a_list_of', { lists }) : layouts ? '' : t('imports.Review.and_pages_that_list_them') })}
      </Check>}
    </section>}
    {pages.counts.total > 0 && <section class="settings-section">
      <h2>{t('imports.Review.pages')}</h2>
      <Check on={choices.pages} change={(on) => void change({ ...choices, pages: on })}>{t('imports.Review.import', { total: count(pages.counts.total, t('imports.Review.page'), t('imports.Review.pages_2')) })}</Check>
      {choices.pages && <Fold title={t('imports.Review.pages_and_their_addresses')}><Samples list={pages.list} total={pages.counts.total} /></Fold>}
    </section>}
    {(conflicts.total > 0 || aside.total > 0 || choices.on_conflict === 'skip') && <section class="settings-section">
      <h2>{t('imports.Review.addresses_in_use')}</h2>
      {aside.total > 0 && <p>{t('imports.Review.of_this_site_that_nobody', { total: count(aside.total, t('imports.Review.draft'), t('imports.Review.drafts')), value: aside.total === 1 ? t('imports.Review.makes') : t('imports.Review.make'), value2: listOf([...aside.list.slice(0, 5).map((path) => `/${path}/`), ...(aside.total > 5 ? [t('imports.Review.more', { value: aside.total - 5 })] : [])]), value3: aside.total === 1 ? t('imports.Review.it_gets') : t('imports.Review.they_get') })}</p>}
      {conflicts.total > 0 && <p>{t('imports.Review.of_the_import_taken_already', { total: count(conflicts.total, t('imports.Review.address'), t('imports.Review.addresses')), value: conflicts.total === 1 ? t('imports.Review.is') : t('imports.Review.are') })}</p>}
      {(conflicts.total > 0 || choices.on_conflict === 'skip') && <Radios name="import-conflict" legend={t('imports.Review.addresses_in_use')} value={choices.on_conflict} change={(on_conflict) => void change({ ...choices, on_conflict })} options={[
        ['rename', t('imports.Review.import_them_under_a_free'), t('imports.Review.the_old_addresses_go_on')],
        ['skip', t('imports.Review.leave_them_out'), t('imports.Review.only_what_has_an_address')],
      ]} />}
      {conflicts.total > 0 && <Fold title={t('imports.Review.which_ones')}>
        <ul class="import-list">{conflicts.list.map((c, i) => <li key={i}>
          <span>{c.origin.title || t('imports.Review.untitled')}</span><small>{c.wanted} {c.given === null ? t('imports.Review.is_left_out') : t('imports.Review.becomes', { given: c.given })}</small>
        </li>)}</ul>
        <More total={conflicts.total} shown={conflicts.list.length} />
      </Fold>}
    </section>}
    <Forms forms={plan.forms} on={choices.forms} change={(forms) => void change({ ...choices, forms })} />
    {(files.total > 0 || (files.unused > 0 && !known)) && <section class="settings-section">
      <h2>{t('imports.Review.pictures_and_files')}</h2>
      <p>{t('imports.Review.into_your_media_library', { total: count(files.total, t('imports.Review.file'), t('imports.Review.files_2')), value: files.total === 1 ? t('imports.Review.goes') : t('imports.Review.go'), value2: files.download > 0 && t('imports.Review.of_them_from_the_web', { download: files.download.toLocaleString() }) })}
        {files.unused > 0 && t('imports.Review.in_the_old_library_but', { unused: count(files.unused, t('imports.Review.more_file_is'), t('imports.Review.more_files_are')), value: files.unused === 1 ? t('imports.Review.it') : t('imports.Review.them') })}</p>
      {hosts.length > 0 && <fieldset class="import-checks"><legend>{t('imports.Review.fetch_files_from')}</legend>
        {hosts.map((h) => <Check key={h.name} on={!choices.skip_hosts.includes(h.name)}
          change={(on) => void change({ ...choices, skip_hosts: toggled(choices.skip_hosts, h.name, !on) })}>{h.name} ({count(h.files, t('imports.Review.file'), t('imports.Review.files_2'))})</Check>)}
      </fieldset>}
    </section>}
    {people.length > 0 && <section class="settings-section">
      <h2>{t('imports.Review.writers')}</h2>
      <p>{t('imports.Review.their_names_come_along_choose')}</p>
      <ul class="import-people">{people.map((p) => <li key={p.slug}><label>
        <span>{p.name}<small>{count(p.items, t('imports.Review.entry'), t('imports.Review.entries_2'))}</small></span>
        <Select value={choices.people[p.slug] ?? ''} onChange={(event) => {
          const { [p.slug]: _, ...rest } = choices.people;
          const id = event.currentTarget.value;
          void change({ ...choices, people: id ? { ...rest, [p.slug]: id } : rest });
        }}>
          <option value="">{t('imports.Review.nobody_here')}</option>
          {plan.members.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
        </Select>
      </label></li>)}</ul>
    </section>}
    {(redirects.total > 0 || !choices.redirects) && <section class="settings-section">
      <h2>{t('imports.Review.old_addresses')}</h2>
      <Check on={choices.redirects} change={(on) => void change({ ...choices, redirects: on })}>
        {t('imports.Review.lead_visitors_from_the_old')}{redirects.total > 0 && ` (${redirects.total.toLocaleString()})`}
      </Check>
      {plan.feeds_wait > 0 && <p>{t('imports.Review.feeds_wait', { count: plan.feeds_wait, number: plan.feeds_wait.toLocaleString() })}</p>}
      {redirects.total > 0 && <Fold title={t('imports.Review.which_ones')}>
        <ul class="import-list">{redirects.list.map((r) => <li key={r.from}><code>{r.from}</code><small>→ /{r.to}{r.to && !r.to.endsWith('.xml') && '/'}</small></li>)}</ul>
        <More total={redirects.total} shown={redirects.list.length} />
      </Fold>}
    </section>}
    {differences > 0 && <section class="settings-section">
      <h2>{t('imports.Review.what_does_not_come_along')}</h2>
      <Differences notes={notes} lost={plan.lost} comments={plan.comments} menus={plan.menus}
        links={{ broken: plan.links.broken, list: plan.links.list.map((l) => ({ href: l.href, place: l.origin })) }} />
    </section>}
    <section class="settings-card import-start">
      {plan.problems.map((problem) => <Problem key={problem}>{problem}</Problem>)}
      {error && <Problem>{error}</Problem>}
      <div class="settings-actions">
        <Button variant="primary" disabled={busy || starting || plan.problems.length > 0} onClick={() => void run()}>{starting ? t('imports.Review.starting') : t('imports.Review.start_the_import')}</Button>
        <span role="status">{busy ? t('imports.Review.working_it_out_again')
          : t('imports.Review.and_you_can_take_it', { items: count(plan.counts.items, t('imports.Review.entry'), t('imports.Review.entries_2')), pages: count(plan.counts.pages, t('imports.Review.page'), t('imports.Review.pages_2')) })}</span>
      </div>
    </section>
  </>;
}
