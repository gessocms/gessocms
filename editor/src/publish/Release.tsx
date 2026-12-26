import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { toLocal, toUtc } from '../collections/zones';
import { bypassHeader } from '../pages/approvals';
import { deskChanged } from '../pages/desk';
import { tomorrowIn } from '../pages/plans';
import { tabUrl } from '../pages/settingsTabs';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { follow, go } from '../ui/route';
import { Screen } from '../ui/Screen';
import { useUnsaved } from '../ui/unsaved';
import { Ask, AskedLine, NOBODY } from './Ask';
import { othersText } from './others';
import { createRelease, draftUrl, releasePath, releaseUrl, seenOf, type Candidate, type Entry, type InTheWay, type Release } from './releases';
import { loadZone, plannedText, siteZone, zonePlace } from './siteZone';
import { stateLine } from './standing';
import './release.css';
import { t } from '../words';

const REVIEW: Record<Release['review'], string> = {
  none: t('publish.Release.nobody_has_looked_at_it'),
  in_review: t('publish.Release.waiting_for_review'),
  changes_requested: t('publish.Release.changes_asked_for'),
  approved: t('publish.Release.approved'),
};
const WHY = {
  submitted: t('publish.Release.you_sent_it_so_somebody'),
  edited: t('publish.Release.some_of_it_is_yours'),
};
type Act = 'submit' | 'approve' | 'request_changes';
const DID: Record<Act, string> = {
  submit: t('publish.Release.it_was_sent_for_review'),
  approve: t('publish.Release.you_approved_everything_in_it'),
  request_changes: t('publish.Release.you_asked_for_changes_whoever'),
};

/** What an entry does, under its name. */
function about(entry: Entry): string {
  if (entry.gone) return t('publish.Release.it_is_in_the_trash');
  if (entry.kind === 'appearance.update') return t('publish.Release.the_look_of_the_site');
  if (entry.kind === 'redirect.create') return t('publish.Release.this_old_address_leads_there');
  if (entry.kind === 'unpublish') return t('publish.Release.it_goes_offline');
  const said = [entry.settled ? t('publish.Release.it_is_online_already_as') : entry.standing ? stateLine(entry.standing) + '.' : ''];
  if (entry.waiting.length) said.push(t('publish.Release.also_goes_online', { waiting: othersText(entry.waiting) }));
  if (entry.needsApproval) said.push(t('publish.Release.it_needs_an_approval'));
  return said.filter(Boolean).join(' ');
}

const inTheWay = (cause: unknown): InTheWay[] | undefined =>
  cause instanceof RequestError && cause.code === 'release' && Array.isArray(cause.body.problems) ? (cause.body.problems as InTheWay[]) : undefined;

/** What a draft is, by the name that the site gave it. */
const kindOf = ({ kind, collection, page_kind }: Candidate): string =>
  page_kind === 'item_template' ? t('collections.AlsoDrafts.design_of_these_pages') : page_kind === 'part' ? t('publish.too.part') : kind === 'page' ? t('pages.home.page') : collection ?? '';

/** Drafts that can go along, found by their title. */
function AddDrafts({ id, take, close }: { id: string; take: (body: unknown) => Promise<boolean>; close: () => void }) {
  const [query, look] = useState('');
  const [chosen, choose] = useState<string[]>([]);
  const [busy, wait] = useState(false);
  const { value, error, reload } = useLoaded(async (signal) => {
    // Not one request for every letter.
    await new Promise((done) => setTimeout(done, query ? 250 : 0));
    signal.throwIfAborted();
    return request<{ drafts: Candidate[]; more: boolean }>(`${releasePath(id)}/drafts?q=${encodeURIComponent(query)}`, { signal });
  }, [id, query]);
  return (
    <Dialog title={t('publish.Release.add_drafts')} class="release-add" onDismiss={() => !busy && close()}>
      <form onSubmit={(event) => {
        event.preventDefault();
        if (busy || !chosen.length) return;
        wait(true);
        void take({ drafts: chosen }).then((done) => (done ? close() : wait(false)));
      }}>
        <label>{t('publish.Release.find_a_draft')}
          <Input type="search" value={query} onInput={(event) => look(event.currentTarget.value)} />
        </label>
        {error ? <LoadError retry={reload}>{t('publish.Release.the_drafts_did_not_load')}</LoadError>
          : !value ? <Skeleton label={t('publish.Release.loading_the_drafts')} />
          : value.drafts.length ? (
            <fieldset disabled={busy}>
              <legend class="sr-only">{t('publish.Release.drafts')}</legend>
              {value.drafts.map((draft) => (
                <label key={draft.id} class="release-pick">
                  <input type="checkbox" checked={chosen.includes(draft.id)} onChange={(event) =>
                    choose(event.currentTarget.checked ? [...chosen, draft.id] : chosen.filter((one) => one !== draft.id))} />
                  <span>{draft.title || t('publish.Release.untitled')}<small>{[kindOf(draft), draft.language].filter(Boolean).join(' · ')}</small></span>
                </label>
              ))}
              {value.more && <small>{t('publish.Release.there_are_more_search_for')}</small>}
            </fieldset>
          ) : <p>{query ? t('publish.Release.no_draft_has_this_in') : t('publish.Release.no_draft_waits_that_is')}</p>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('publish.Release.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy || !chosen.length}>{t('publish.Release.add')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

/** An old address that leads somewhere from then on. */
function AddRedirect({ entries, send, close }: { entries: Entry[]; send: (body: unknown) => Promise<void>; close: () => void }) {
  const places = entries.filter(({ kind, gone }) => !gone && (kind === 'page' || kind === 'item'));
  const [from, write] = useState('');
  const [to, lead] = useState(places[0]?.targetId ?? '');
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  return (
    <Dialog title={t('publish.Release.add_a_redirect')} class="release-add" onDismiss={() => !busy && close()}>
      <form onSubmit={(event) => {
        event.preventDefault();
        wait(true);
        errors.clear();
        send({ change: { kind: 'redirect.create', from: from.trim(), to } }).then(close, (cause) => {
          errors.fail(cause);
          wait(false);
        });
      }}>
        <label>{t('publish.Release.old_address')}
          <Input required value={from} placeholder="/old-page" disabled={busy} onInput={(event) => write(event.currentTarget.value)} {...errors.at('from')} />
        </label>
        {errors.note('from')}
        <label>{t('publish.Release.leads_to')}
          <select class="g-select" value={to} disabled={busy} onChange={(event) => lead(event.currentTarget.value)}>
            {places.map((place) => <option key={place.id} value={place.targetId}>{place.title}</option>)}
          </select>
        </label>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('publish.Release.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy || !from.trim() || !to}>{t('publish.Release.add')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

function Row({ entry, problem, edit, remove }: { entry: Entry; problem?: string; edit: boolean; remove: () => void }) {
  const url = draftUrl(entry);
  return (
    <li>
      <div>
        {url ? <a href={url} onClick={entry.kind === 'item' ? follow : undefined}>{entry.title}</a> : <strong>{entry.title}</strong>}
        {entry.language && <Badge tone="plain">{entry.language}</Badge>}
        <p>{about(entry)}</p>
        {problem && <p class="field-error" role="alert">{problem}</p>}
      </div>
      {edit && <Button variant="ghost" aria-label={t('publish.Release.take_out', { title: entry.title })} onClick={remove}>{t('publish.Release.take_out_2')}</Button>}
    </li>
  );
}

/** One release: what is in it, its one review, its one day, and the way back. */
export function ReleaseScreen({ siteId, id }: { siteId: string; id: string }) {
  const { value: release, error, reload, set } = useLoaded(async (signal) => {
    const [found] = await Promise.all([request<Release>(releasePath(id), { signal }), loadZone()]);
    return found;
  }, [id]);
  const [busy, wait] = useState(false);
  const [adding, add] = useState<'' | 'drafts' | 'redirect'>('');
  const [asking, question] = useState<'' | 'delete' | 'back'>('');
  const [problems, tell] = useState<InTheWay[]>();
  const [said, say] = useState('');
  const [failed, fail] = useState('');
  const [note, write] = useState('');
  const [ask, choose] = useState(NOBODY);
  const [day, plan] = useState('');
  const [reason, explain] = useState('');
  const [naming, rename] = useState<string>();
  const errors = useFieldErrors({ publishAt: 'publish_at' });
  const answer = useRef<HTMLParagraphElement>(null);
  const { mayClose, done } = useUnsaved(!!note.trim() || !!reason.trim());
  const path = releasePath(id);
  useLayoutEffect(() => {
    if (said) answer.current?.focus({ preventScroll: true });
  }, [said]);
  // Somebody else decided something.
  useEffect(() => {
    const again = () => document.hidden || reload();
    addEventListener('gesso:desk', again);
    return () => removeEventListener('gesso:desk', again);
  }, []);

  const back = { label: t('publish.Release.calendar'), href: tabUrl('Calendar'), onClick: (event: MouseEvent) => (mayClose() ? follow(event) : event.preventDefault()) };
  if (!release) {
    return <Screen title={t('publish.Release.release')} back={back}>{error ? <LoadError retry={reload}>{error}</LoadError> : <Skeleton rows label={t('publish.Release.loading_the_release')} />}</Screen>;
  }
  const { entries, state, review } = release;
  const allowed = release.can;
  const waits = state === 'open' || state === 'planned';
  const editable = allowed.edit && state === 'open';
  const needs = entries.some((entry) => entry.needsApproval);
  const zone = siteZone();

  /** Do something, show what is there after it, and say what came of it. */
  async function run(work: () => Promise<Release | void>, then = ''): Promise<boolean> {
    if (busy) return false;
    wait(true);
    say('');
    fail('');
    tell(undefined);
    errors.clear();
    try {
      const next = await work();
      if (next) set(next);
      // The server has it, and the host of the pages could not follow yet.
      const late = next && (next as Release & { error?: string | null }).error;
      if (late) fail(late);
      say(then);
      deskChanged();
      return true;
    } catch (cause) {
      const stops = inTheWay(cause);
      if (stops) {
        tell(stops);
        fail(messageOf(cause));
      } else errors.fail(cause);
      if (cause instanceof RequestError && cause.status === 409) reload();
      return false;
    } finally {
      wait(false);
    }
  }
  const post = (step: string, body: unknown, headers?: Record<string, string>) => request<Release>(`${path}/${step}`, { method: 'POST', body, headers });
  const seen = () => seenOf(release!);
  const decide = (action: Act) => run(async () => {
    if (action === 'request_changes' && !note.trim()) throw fieldProblem('note', t('publish.Release.say_what_should_change'));
    const next = await post('review', { action, note: note.trim(), seen: seen(), ...(action === 'submit' && { reviewers: ask.reviewers, due_on: ask.due || null }) });
    write('');
    choose(NOBODY);
    return next;
  }, DID[action]);
  const past = () => (needs ? bypassHeader(reason) : undefined);
  const publish = () => run(async () => {
    const next = await post('publish', { seen: seen() }, past());
    explain('');
    return next;
  }, t('publish.Release.all_of_it_is_online'));
  const schedule = () => run(async () => {
    const at = toUtc(local, zone);
    if (!at || !(Date.parse(at) > Date.now())) throw fieldProblem('publish_at', t('publish.Release.choose_a_time_that_is'));
    const next = await post('schedule', { publishAt: at, seen: seen() }, past());
    plan('');
    explain('');
    return next;
  }, t('publish.Release.it_is_planned'));
  const local = day || (release.publishAt && Date.parse(release.publishAt) > Date.now() ? toLocal(release.publishAt, zone) : tomorrowIn(zone));
  const ready = allowed.publish && entries.length > 0 && (!needs || (allowed.bypass && reason.trim().length >= 3));

  const where: ComponentChildren = state === 'planned' && release.publishAt
    ? <>{t('publish.Release.goes_online', { publishAt: plannedText(release.publishAt, true), plannedBy: release.plannedBy && <>{t('publish.Release.planned_by')} <bdi>{release.plannedBy}</bdi></> })}</>
    : state === 'published' && release.publishedAt ? <>{t('publish.Release.online_since', { publishedAt: plannedText(release.publishedAt, true), publishedBy: release.publishedBy && <>{t('publish.Release.published_by')} <bdi>{release.publishedBy}</bdi></> })}</>
    : state === 'put_back' ? t('publish.Release.it_was_online_what_was')
    : t('publish.Release.nothing_of_it_is_online');

  const actions = <>
    {allowed.edit && waits && <Button variant="ghost" disabled={busy} onClick={() => rename(release.name)}>{t('publish.Release.rename')}</Button>}
    {allowed.edit && waits && <Button variant="ghost" disabled={busy} onClick={() => question('delete')}>{t('publish.Release.delete')}</Button>}
    {allowed.putBack && <Button disabled={busy} onClick={() => question('back')}>{t('publish.Release.put_back_what_was_there')}</Button>}
    {state === 'put_back' && allowed.edit && <Button variant="primary" disabled={busy} onClick={() => void run(async () => {
      const next = await createRelease(siteId, release.name, id);
      go(releaseUrl(next.id));
    })}>{t('publish.Release.prepare_it_again')}</Button>}
  </>;

  return (
    <Screen title={release.name} back={back} actions={actions} about={where} class="release">
      {said && <p class="release-said" ref={answer} tabIndex={-1} role="status">{said}</p>}
      {failed && <Problem>{failed}</Problem>}
      {release.reason && waits && <p class="release-stopped" role="status">{t('publish.Release.it_did_not_go_online', { reason: release.reason })}</p>}
      {errors.rest()}

      <section aria-labelledby="release-what">
        <header><h2 id="release-what">{t('publish.Release.what_is_in_it')}</h2>
          {editable && <div class="screen-actions">
            {entries.some(({ kind }) => kind === 'page' || kind === 'item') && <Button variant="ghost" disabled={busy} onClick={() => add('redirect')}>{t('publish.Release.add_a_redirect')}</Button>}
            <Button disabled={busy} onClick={() => add('drafts')}>{t('publish.Release.add_drafts')}</Button>
          </div>}
        </header>
        {entries.length ? (
          <ul class="rows">{entries.map((entry) => (
            <Row key={entry.id} entry={entry} edit={editable} problem={problems?.find((one) => one.id === entry.targetId)?.message}
              remove={() => void run(() => request<Release>(`${path}/entries/${encodeURIComponent(entry.id)}`, { method: 'DELETE' }))} />
          ))}</ul>
        ) : <Empty title={t('publish.Release.nothing_is_in_it_yet')}>{t('publish.Release.add_the_drafts_that_belong')}</Empty>}
        {allowed.publish && waits && entries.length > 0 && <Button variant="ghost" disabled={busy} onClick={() => void run(async () => {
          const { problems } = await request<{ problems: InTheWay[] }>(path + '/check', { method: 'POST' });
          tell(problems);
        })}>{t('publish.Release.check_whether_it_could_go')}</Button>}
        {problems && !failed && <p role="status">{problems.length ? t('publish.Release.not_yet_what_is_in') : t('publish.Release.all_of_it_could_go')}</p>}
      </section>

      {waits && entries.length > 0 && (
        <section aria-labelledby="release-review">
          <h2 id="release-review">{t('publish.Release.review')}</h2>
          <p><strong>{release.moved ? t('publish.Release.something_was_changed_after_it') : REVIEW[review]}</strong>
            {review !== 'none' && release.submittedBy && <> {t('publish.Release.sent_by')} <bdi>{release.submittedBy}</bdi>.</>}
            {review === 'approved' && release.reviewedBy && <> {t('publish.Release.looked_at_by')} <bdi>{release.reviewedBy}</bdi>.</>}</p>
          <AskedLine asked={release.asked} due={release.dueOn} />
          {release.reviewNote && <blockquote>{release.reviewNote}</blockquote>}
          {review === 'in_review' && release.conflict && <p>{WHY[release.conflict]}</p>}
          {(allowed.submit || allowed.approve || allowed.requestChanges) && <>
            <label>{t('publish.Release.note')}
              <textarea rows={2} maxLength={2000} value={note} disabled={busy} onInput={(event) => write(event.currentTarget.value)} {...errors.at('note')} />
            </label>
            {errors.note('note')}
          </>}
          {allowed.submit && <Ask people={release.canAsk} value={ask} set={choose} disabled={busy} errors={errors} />}
          <div class="release-does">
            {allowed.requestChanges && <Button disabled={busy} onClick={() => void decide('request_changes')}>{t('publish.Release.ask_for_changes')}</Button>}
            {allowed.approve && <Button variant="primary" disabled={busy} onClick={() => void decide('approve')}>{t('publish.Release.approve')}</Button>}
            {allowed.submit && <Button variant={needs ? 'primary' : 'secondary'} disabled={busy} onClick={() => void decide('submit')}>{t('publish.Release.send_for_review')}</Button>}
          </div>
        </section>
      )}

      {waits && entries.length > 0 && can('publish') && (
        <section aria-labelledby="release-when">
          <h2 id="release-when">{t('publish.Release.when')}</h2>
          {needs && !allowed.bypass && <p>{t('publish.Release.it_can_go_online_once')}</p>}
          {needs && allowed.bypass && (
            <label>{t('publish.Release.reason_to_go_ahead_without')}
              <Input value={reason} maxLength={200} disabled={busy} onInput={(event) => explain(event.currentTarget.value)} />
              <small>{t('publish.Release.the_reason_is_kept_in')}</small>
            </label>
          )}
          {state === 'planned' ? (
            <div class="release-does">
              <Button disabled={busy} onClick={() => void run(() => request<Release>(path + '/schedule', { method: 'DELETE' }), t('publish.Release.the_day_is_taken_back'))}>{t('publish.when.off')}</Button>
              <Button variant="primary" disabled={busy || !ready} onClick={() => void publish()}>{t('publish.Release.publish_now')}</Button>
            </div>
          ) : <>
            <label>{t('publish.Release.day_and_time', { zone: zonePlace(zone) })}
              <Input type="datetime-local" value={local} disabled={busy} onInput={(event) => plan(event.currentTarget.value)} {...errors.at('publish_at')} />
            </label>
            {errors.note('publish_at')}
            <small>{t('publish.Release.on_that_day_what_is')}</small>
            <div class="release-does">
              <Button disabled={busy || !ready} onClick={() => void schedule()}>{t('publish.Release.schedule')}</Button>
              <Button variant="primary" disabled={busy || !ready} onClick={() => void publish()}>{t('publish.Release.publish_now')}</Button>
            </div>
          </>}
        </section>
      )}

      {adding === 'drafts' && <AddDrafts id={id} close={() => add('')} take={(body) => run(() => post('entries', body))} />}
      {adding === 'redirect' && <AddRedirect entries={entries} close={() => add('')} send={async (body) => set(await post('entries', body))} />}
      {asking && (
        <Dialog title={asking === 'delete' ? t('publish.Release.delete_this_release') : t('publish.Release.put_back_what_was_there_2')} onDismiss={() => !busy && question('')}>
          <p>{asking === 'delete' ? t('publish.Release.the_drafts_in_it_stay') : t('publish.Release.everything_of_this_release_goes')}</p>
          <div class="confirm-actions">
            <Button disabled={busy} onClick={() => question('')}>{t('publish.Release.leave_it')}</Button>
            <Button variant="danger" disabled={busy} onClick={() => void run(async () => {
              const which = asking;
              question('');
              if (which === 'back') return post('put-back', undefined);
              await request(path, { method: 'DELETE' });
              done();
              go(tabUrl('Calendar'));
            }, asking === 'back' ? t('publish.Release.what_was_there_before_is') : '')}>{asking === 'delete' ? t('publish.Release.delete') : t('publish.Release.put_it_back')}</Button>
          </div>
        </Dialog>
      )}
      {naming !== undefined && (
        <Dialog title={t('publish.Release.rename_the_release')} onDismiss={() => !busy && rename(undefined)}>
          <form onSubmit={(event) => {
            event.preventDefault();
            void run(() => request<Release>(path, { method: 'PATCH', body: { name: naming.trim(), note: release.note } })).then((ok) => ok && rename(undefined));
          }}>
            <label>{t('publish.Release.name')}<Input required maxLength={100} value={naming} disabled={busy} onInput={(event) => rename(event.currentTarget.value)} {...errors.at('name')} /></label>
            {errors.note('name')}
            <div class="confirm-actions"><Button type="submit" variant="primary" disabled={busy || !naming.trim()}>{t('publish.Release.save')}</Button></div>
          </form>
        </Dialog>
      )}
    </Screen>
  );
}
