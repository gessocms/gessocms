import { Fragment, type ComponentChildren } from 'preact';
import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { useArrived } from '../ui/arrived';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { toLocal, toUtc } from '../collections/zones';
import { Approval, isReady, mayGoAnyway, type ApprovalState } from '../pages/Approval';
import { viewUrl } from '../pages/views';
import { isAhead, keepTime, tomorrowIn, type Plan } from '../pages/plans';
import { can, everywhere } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsavedInside } from '../ui/unsaved';
import { AlsoDrafts } from './AlsoDrafts';
import type { TypedEnd } from './Later';
import { More } from './More';
import { laterTitle } from './moreLater';
import { along, checksOf, chosenAtFirst, isMoved, isUnseen, olderText, rememberLeft, sorted, stillChosen, worstOf, type Belongs, type Checks, type Finding, type Others } from './checks';
import { othersText } from './others';
import { releaseUrl } from './releases';
import { useRound } from './round';
import { follows } from './plan';
import { loadZone, plannedText, siteZone } from './siteZone';
import { askFor, needsApproval } from '../pages/approvals';
import { waits } from './standing';
import { plannedFor, type Done, type Mending, type Subject, type With } from './subject';
import { partsLeft, tell } from './went';
import { When, type Time } from './When';
import './panel.css';
import { t } from '../words';

export interface PanelProps {
  subject: Subject;
  mend: Mending;
  /** What the button found out already. */
  known?: Checks;
  /** Somebody came to choose a day, or to see what changed. */
  start?: 'day' | 'changes';
  /** What the draft would change for visitors. `revision` names the draft that is shown. */
  changes: (about: { revision: string; close: () => void; busy: boolean; unread: boolean }) => ComponentChildren;
  /** A design has no place in the menu, and an item goes into lists. */
  close: () => void;
  /** It went online, is planned, or was sent. */
  changed?: () => void;
}

interface Loaded {
  checks: Checks;
  approval: ApprovalState;
  plan: Plan | null;
}

/** Everything there is to decide before something goes online, for pages and items alike. */
export function PublishPanel({ subject, mend, known, start, changes, close, changed }: PanelProps) {
  const { kind, id, one } = subject;
  // What an item is called is somebody's own word, and fits into no sentence of every language.
  const page = kind === 'page';
  const path = `/${kind}s/${encodeURIComponent(id)}`;
  const [found, setFound] = useState<Loaded>();
  const [failed, fail] = useState('');
  const [attempt, retry] = useState(0);
  const [chosen, choose] = useState<ReadonlySet<string>>(() => chosenAtFirst(known?.drafts));
  const shown = useRef(known);
  const [asked, toMenu] = useState<boolean>();
  const [links, link] = useState(true);
  const [time, setTime] = useState<Time>({ day: start === 'day', local: '' });
  const [seen, see] = useState(start === 'changes');
  const [busy, wait] = useState<'' | 'go' | 'other'>('');
  /** It would leave the release that it waits in. */
  const [alone, askAlone] = useState<{ headers?: Record<string, string> }>();
  /** An end date that is typed further down and not saved. */
  const end = useRef<TypedEnd | undefined>(undefined);
  const errors = useFieldErrors({ publishAt: 'publish_at' });
  const { mayClose } = useUnsavedInside();
  const publisher = can('publish');

  useEffect(() => {
    let live = true;
    fail('');
    (async () => {
      await subject.flush();
      // First what is sent back later: whatever is shown is then as new, or newer.
      const checks = known && !attempt ? known : await checksOf(kind, id);
      const [approval, plan] = await Promise.all([
        request<ApprovalState>(path + '/approval'),
        request<Plan | null>(path + '/schedule'),
        loadZone(),
      ]);
      if (!live) return;
      const before = shown.current;
      shown.current = checks;
      setFound({ checks, approval, plan });
      choose((chosen) => (before ? stillChosen(before.drafts, checks.drafts, chosen) : chosenAtFirst(checks.drafts)));
      const planned = !checks.release && plan?.status === 'pending' && isAhead(plan) ? toLocal(plan.publish_at, siteZone()) : '';
      setTime((old) => ({ day: !checks.release && (old.day || !!planned), local: old.local || planned || tomorrowIn(siteZone()) }));
      if (approval.can_approve || approval.can_request_changes) see(true);
    })().catch((cause: unknown) => live && fail(messageOf(cause)));
    return () => {
      live = false;
    };
  }, [attempt]);

  const leave = () => void (!busy && mayClose() && close());
  const again = () => retry((n) => n + 1);
  // The edits it waited for are saved, so it goes on by itself.
  useArrived(failed, again);
  useRound(id, () => !busy && again());

  /** Run something the buttons do, and say here what went wrong. */
  async function run(what: 'go' | 'other', work: () => Promise<void>) {
    if (busy) return;
    wait(what);
    errors.clear();
    try {
      await work();
    } catch (cause) {
      errors.fail(cause);
      if (isMoved(cause)) see(cause.body.id === id);
      // Something else may stand in the way than what was found before.
      if (what === 'go') again();
    } finally {
      wait('');
    }
  }
  /** Posts that nothing leads to are found by nobody. Their list has to be online by then. */
  const list = () => found!.checks.list ?? undefined;
  const placed = () => everywhere() && found!.checks.menu === false && (!list() || list()!.online || chosen.has(list()!.id));
  const inMenu = () => placed() && (asked ?? !!list());
  /** Nobody finds the first translation unless something leads to it. */
  const linked = () => everywhere() && found!.checks.languages === false && links;
  const taken = (): With => ({ seen: found!.checks.seen, also: along(found!.checks.drafts, chosen), menu: inMenu() || undefined, languages: linked() || undefined });
  /** A list that goes out too and that nothing leads to: nobody would find it. */
  const lost = () => (kind === 'item' ? found!.checks.drafts.find((draft) => draft.kind === 'page' && !draft.in_menu && draft.path !== '/' && chosen.has(draft.id))?.title ?? (placed() ? list()?.title : undefined) : undefined);
  /** Something is online or planned, and the end date that belongs to it was not taken. It stays in sight. */
  const endIsOpen = async () => {
    await subject.refresh();
    changed?.();
    again();
  };
  /** A review that the site does not ask for ends when an owner publishes without it. */
  const endReview = async () => {
    const { approval } = found!;
    if (!mayGoAnyway(approval)) return;
    const next = await request<ApprovalState>(path + '/approval', { method: 'POST', body: { action: 'withdraw', revision: approval.revision } });
    setFound({ ...found!, approval: next });
  };
  const publish = (headers?: Record<string, string>) => run('go', async () => {
    const typed = end.current;
    const live = found!.checks.standing.public;
    if (typed && !(typed.fits(subject.due) && (!live || (await typed.save())))) return;
    await endReview();
    const what = taken();
    let done: Done;
    try {
      done = await subject.publish(what, headers);
    } catch (cause) {
      // The draft was approved, and what leads to it was not.
      if (!subject.siteId || !needsApproval(cause) || !(what.menu || what.languages)) throw cause;
      const ids = [id, ...(what.also ?? []).map((one) => one.id)];
      await askFor({ siteId: subject.siteId, kind: 'pages.publish', targetId: id, change: { ids, menu: what.menu, languages: what.languages }, drafts: ids, sent: close });
      return;
    }
    rememberLeft(found!.checks.drafts, chosen);
    // What nobody sees yet can have an end only now.
    if (typed && !live && !(await typed.save())) return endIsOpen();
    close();
    const at = plannedFor(done);
    if (at) tell({ what: 'planned', subject, at, list: inMenu() ? undefined : lost() });
    if (!at) tell({ what: 'online', subject, done, list: lost(), menu: inMenu(), unseen: isUnseen(found!.checks, chosen), parts: partsLeft(found!.checks.drafts, chosen) });
    changed?.();
  });
  const schedule = () => run('go', async () => {
    const at = toUtc(time.local, siteZone());
    if (!at || !(Date.parse(at) > Date.now())) throw fieldProblem('publish_at', t('publish.when.past'));
    const typed = end.current;
    const live = found!.checks.standing.public;
    if (typed && !(typed.fits(at) && (!live || (await typed.save())))) return;
    const { seen, also, menu, languages } = taken();
    await endReview();
    const planned = await request<Plan>(path + '/schedule', {
      method: 'POST',
      body: { publish_at: at, revision: found!.approval.revision, seen, with: also, menu, languages },
    });
    rememberLeft(found!.checks.drafts, chosen);
    if (typed && !live && !(await typed.save())) return endIsOpen();
    await subject.refresh();
    close();
    tell({ what: 'planned', subject, at: planned.publish_at, list: menu ? undefined : lost() });
    changed?.();
  });
  const callOff = (all: boolean) => run('other', async () => {
    await request(path + '/schedule' + (all ? '?with=true' : ''), { method: 'DELETE' });
    await subject.refresh();
    setTime((old) => ({ ...old, day: false }));
    changed?.();
    again();
  });
  const keep = (plan: Plan) => run('other', async () => {
    await keepTime(kind, id, plan, found!.checks.seen);
    await subject.refresh();
    changed?.();
    again();
  });

  if (!found) {
    return (
      <Dialog class="publish-panel" title={publisher ? t('publish.button') : page ? t('publish.panel.look_page') : t('publish.panel.look', { one })} onDismiss={leave}>
        {failed
          ? <p role="alert">{failed} <Button onClick={again}>{t('publish.panel.again')}</Button></p>
          : <p role="status">{t('publish.panel.loading')}</p>}
      </Dialog>
    );
  }

  const { checks, approval, plan } = found;
  const { standing } = checks;
  const release = checks.release ?? undefined;
  const go = (headers?: Record<string, string>) => (release ? askAlone({ headers }) : void publish(headers));
  const open = waits(standing);
  const anyway = mayGoAnyway(approval);
  const ready = publisher && (isReady(approval) || anyway);
  const offers = ready && open ? checks.drafts : [];
  const parts = sorted(checks, offers.length ? chosen : undefined, mend.has);
  const stopped = parts.stop.length > 0 || worstOf(checks.drafts, chosen) === 'stop';
  const planned = plan?.status === 'pending' ? plan : undefined;
  const stopped_plan = plan?.status === 'stale' && isAhead(plan) ? plan : undefined;
  const review = (can('edit') || can('approve')) && (
    <Approval
      id={id} kind={kind} one={one} value={approval} busy={!!busy}
      wait={(on) => wait(on ? 'other' : '')}
      update={(next) => {
        setFound({ ...found, approval: next });
        void subject.refresh();
        changed?.();
        // What publishing sends back says where the review stands.
        again();
      }}
      publish={publisher && open && !stopped ? go : undefined}
    />
  );
  const when = subject.due ? plannedText(subject.due) : time.day && time.local ? plannedText(toUtc(time.local, siteZone())) : '';
  const title = !publisher || !open ? (page ? t('publish.panel.look_page') : t('publish.panel.look', { one }))
    : standing.public ? (page ? t('publish.panel.changes_page') : t('publish.panel.changes', { one }))
    : page ? t('publish.panel.first_page') : t('publish.panel.first', { one });

  // Beside the panel and not in it, where it would have the styles of the panel.
  return (<>
    <Dialog class="publish-panel" title={title} onDismiss={leave}>
      <div class="panel-effect"><p>{open ? effect(checks, when) + (chosen.size && offers.length ? ' ' + t('publish.effect.also', { count: chosen.size }) : '') : t('publish.effect.same')}
        {open && !publisher && ` ${t('publish.effect.notYou')}`}</p>
      {checks.path && (
        <p><a href={`/api/editor${path}/preview`} target="_blank" rel="noopener">{t('publish.panel.see')}</a></p>
      )}</div>
      <AlsoOnline others={checks.waiting} seen={seen} see={() => see(!seen)} own={standing.public && open} />
      {seen && <section class="panel-changes">{changes({ revision: approval.revision, close, busy: !!busy, unread: !!standing.unreadBy })}</section>}
      {release && open && (
        <p role="status">{release.publishAt
          ? <span>{t('publish.Panel.belongs_planned', { name: named(release), when: plannedText(release.publishAt, true) })}</span>
          : <span>{t('publish.Panel.belongs', { name: named(release) })}</span>}</p>
      )}
      {!ready && !release && planned && open && (
        <p role="status">{t('publish.when.planned', { when: plannedText(planned.publish_at, true) })} {follows(planned, approval)}</p>
      )}
      {(!ready || anyway) && review}
      <Findings title={t('publish.problems.stop')} rows={parts.stop} mend={mend} leave={leave} mended={again} tone="stop" />
      <Findings title={t('publish.problems.look')} rows={parts.look} mend={mend} leave={leave} mended={again} tone="look" />
      <AlsoDrafts drafts={offers} chosen={chosen} choose={(next) => choose(next)} disabled={!!busy} />
      {ready && open && placed() && (
        <label class="panel-menu">
          <input type="checkbox" checked={inMenu()} disabled={!!busy} onChange={(e) => toMenu(e.currentTarget.checked)} />
          <span>{checks.list ? t('publish.menu.list', { list: checks.list.title }) : t('publish.menu.label')}<small>{checks.list ? t('publish.menu.listHint') : t('publish.menu.hint')}</small></span>
        </label>
      )}
      {ready && open && everywhere() && checks.languages === false && (
        <label class="panel-menu">
          <input type="checkbox" checked={links} disabled={!!busy} onChange={(e) => link(e.currentTarget.checked)} />
          <span>{t('publish.languages.label')}<small>{t('publish.languages.hint')}</small></span>
        </label>
      )}
      {ready && open && !release && (
        <When time={time} set={(next) => { errors.clear(); setTime(next); }} plan={plan} approval={approval} due={subject.due} start={start === 'day'} disabled={!!busy} errors={errors}>
          {stopped_plan && <Button disabled={!!busy} onClick={() => void keep(stopped_plan)}>{t('publish.when.keep')}</Button>}
          {planned?.current === false && isAhead(planned) && <Button disabled={!!busy} onClick={() => void keep(planned)}>{t('publish.when.use')}</Button>}
          {planned && <div class="panel-off">
            <Button disabled={!!busy} onClick={() => void callOff(false)}>{t('publish.when.off')}</Button>
            {!!planned.with?.length && <Button disabled={!!busy} onClick={() => void callOff(true)}>{t('publish.when.offAll', { n: planned.with.length + 1 })}</Button>}
          </div>}
        </When>
      )}
      {ready && !anyway && review}
      {!checks.lays && (publisher || can('edit')) && (
        <More title={laterTitle()} class="panel-older">
          {({ Later }) => <Later kind={kind} id={id} siteId={subject.siteId} standing={standing} release={release} starts={subject.due ?? (time.day ? toUtc(time.local, siteZone()) : undefined)}
            hold={(typed) => { end.current = typed; }} flush={subject.flush} changed={() => {
            void subject.refresh();
            changed?.();
            again();
          }} />}
        </More>
      )}
      <Older parts={parts} mend={mend} leave={leave} />
      {errors.rest()}
      <div class="panel-foot">
        <p class="panel-passed" title={t('publish.problems.listed')}>
          <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 8.5l3.2 3.2L13 5" /></svg>
          {parts.stop.length || parts.look.length ? t('publish.problems.fine') : t('publish.problems.allFine')}
        </p>
        <Button disabled={!!busy} onClick={leave}>{ready && open ? t('publish.panel.notYet') : t('publish.panel.close')}</Button>
        {ready && open && !(release && subject.due) && (time.day && !subject.due
          ? <Button variant="primary" disabled={!!busy || stopped || !time.local} onClick={() => void schedule()}>{busy === 'go' ? t('publish.scheduling') : t('publish.schedule')}</Button>
          : <Button variant="primary" disabled={!!busy || stopped} onClick={() => go()}>{busy === 'go' ? (subject.due ? t('publish.scheduling') : t('publish.publishing')) : subject.due ? t('publish.schedule') : t('publish.button')}</Button>)}
      </div>
    </Dialog>
    {alone && release && (
      <Dialog title={t('publish.Panel.publish_it_alone')} onDismiss={() => askAlone(undefined)}>
        <p>{t('publish.Panel.the_rest_of_release_stays', { name: <bdi>{release.name}</bdi> })}</p>
        <div class="confirm-actions">
          <Button onClick={() => askAlone(undefined)}>{t('publish.panel.notYet')}</Button>
          <Button variant="primary" onClick={() => { askAlone(undefined); void publish(alone.headers); }}>{t('publish.Panel.publish_alone')}</Button>
        </div>
      </Dialog>
    )}
  </>);
}

/** The screen of a release is for people who work on the whole site. */
const named = ({ id, name }: Belongs) => everywhere() ? <a href={releaseUrl(id)}><bdi>{name}</bdi></a> : <bdi>{name}</bdi>;

/** What will happen, in one sentence. */
export function effect({ path, url, standing, shownOn, lays }: Pick<Checks, 'path' | 'url' | 'standing' | 'shownOn' | 'lays'>, when = ''): string {
  if (shownOn) {
    return shownOn.everywhere ? t('publish.effect.everywhere')
      : shownOn.pages ? t('publish.effect.pages', { count: shownOn.pages })
      : t('publish.effect.nowhere');
  }
  if (lays) return t('publish.effect.design', { many: lays.toLowerCase() });
  const address = (url ?? path)?.replace(/^https?:\/\//, '');
  if (!address) return standing.public ? t('publish.effect.noAddressChange') : t('publish.effect.noAddress');
  if (address === '/' && !standing.public) return when ? t('publish.effect.homeLater', { when }) : t('publish.effect.home');
  if (standing.public) return when ? t('publish.effect.changeLater', { address, when }) : t('publish.effect.change', { address });
  return when ? t('publish.effect.firstLater', { address, when }) : t('publish.effect.first', { address });
}

/** `Also goes online: changes by Ana, changes by Claude that nobody has kept`, and the way to see it. */
function AlsoOnline({ others, seen, see, own }: { others: Others[]; seen: boolean; see: () => void; own: boolean }) {
  if (!others.length) return own ? <p><Button variant="ghost" aria-expanded={seen} onClick={see}>{seen ? t('publish.others.ownHide') : t('publish.others.own')}</Button></p> : null;
  return (
    <p class="panel-others">
      <strong>{t('publish.others.title')}</strong>{' '}
      {othersText(others)}.{' '}
      <Button variant="ghost" aria-expanded={seen} onClick={see}>{seen ? t('publish.others.hide') : t('publish.others.see')}</Button>
    </p>
  );
}

function Findings({ title, rows, tone, mend, leave, mended }: {
  title: string;
  rows: Finding[];
  tone: 'stop' | 'look';
  mend: Mending;
  leave: () => void;
  mended: () => void;
}) {
  if (!rows.length) return null;
  return (
    <section class={`panel-findings is-${tone}`}>
      <h3>{title}</h3>
      <ul>
        {rows.map((f, i) => (
          <li key={f.code + f.message}>
            {f.title !== rows[i - 1]?.title && <strong>{f.title}</strong>}
            <span>{f.message}</span>
            {/* Once, below everything that is not in the translation. */}
            <Mend finding={f.translation && rows[i + 1]?.translation ? { ...f, translation: undefined } : f} mend={mend} leave={leave} mended={mended} />
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The button that solves it. */
function Mend({ finding, mend, leave, mended }: { finding: Finding; mend: Mending; leave: () => void; mended?: () => void }) {
  const picture = mended && mend.picture?.(finding);
  if (picture) return <Describe {...picture} mended={mended} />;
  if (finding.samples) return <Samples finding={finding} mend={mend} after={(work) => { leave(); requestAnimationFrame(work); }} />;
  if (finding.places) {
    return <span class="panel-places">{finding.places.map(({ id, kind, title }) => id
      ? <a key={id} href={`?${kind === 'item' ? 'item' : 'page'}=${encodeURIComponent(id)}`}>{t('publish.problems.openIt', { title })}</a>
      : can('manageAppearance') && <a key="frame" href="?tab=Navigation">{t('publish.problems.menu')}</a>)}</span>;
  }
  if (finding.translation) {
    const { lang, kind, id } = finding.translation;
    return <a href={`?tab=Languages&${new URLSearchParams({ lang, translate: `${kind}/${id}` })}`}>{t('publish.problems.beside')}</a>;
  }
  if (finding.changes) return <Many finding={finding} site={mend.site} mended={mended} />;
  if (finding.code === 'sample_frame') {
    return can('publish') ? <a href="?tab=Navigation">{t('publish.problems.footer')}</a> : null;
  }
  if (finding.code === 'site_links') {
    return can('publish') ? <a href="?tab=Navigation">{t('publish.problems.menu')}</a> : null;
  }
  const after = (work: () => void) => () => {
    leave();
    // The dialog gives the cursor back first.
    requestAnimationFrame(work);
  };
  if (mend.google && ['title', 'description', 'noindex', 'social_image'].includes(finding.code)) {
    return <Button variant="ghost" onClick={after(mend.google)}>{t('publish.problems.google')}</Button>;
  }
  return mend.has(finding) ? <Button variant="ghost" onClick={after(() => mend.reveal(finding))}>{t('publish.problems.go')}</Button> : null;
}

/** Changes for many locations that a draft meets, and the way to end the one that keeps an old price. */
function Many({ finding, site, mended }: { finding: Finding; site?: string; mended?: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const end = (id: string) => {
    wait(true);
    fail('');
    request(`/sites/${encodeURIComponent(site!)}/locations/changes/${encodeURIComponent(id)}`, { method: 'DELETE' })
      .then(mended, (cause) => fail(messageOf(cause))).finally(() => wait(false));
  };
  return <span class="panel-places">
    {everywhere() && finding.changes!.map(({ id, title }) => <Fragment key={id}>
      <a href={viewUrl('changes')}>{t('publish.problems.openIt', { title })}</a>
      {finding.code === 'local_price' && site && mended && can('publish') && <Button variant="ghost" disabled={busy} onClick={() => end(id)}>{t('publish.problems.end_many', { title })}</Button>}
    </Fragment>)}
    {error && <span class="field-error" role="alert">{error}</span>}
  </span>;
}

/** Everything that is still from the example, with the way to each. */
function Samples({ finding, mend, after }: { finding: Finding; mend: Mending; after: (work: () => void) => void }) {
  return (
    <details class="panel-samples">
      <summary>{t('publish.problems.example')}</summary>
      <ul>{finding.samples!.map(({ text, what, at }) => {
        const one = { ...finding, nodes: at ? [at] : [], fields: at ? [at] : [] };
        const go = at ? mend.has(one) && (() => mend.reveal(one)) : mend.google;
        const name = what === 'picture' ? t('publish.problems.examplePicture', { text }) : at ? text : t('publish.problems.exampleGoogle', { text });
        return <li key={`${at} ${text}`}>{go ? <Button variant="ghost" onClick={() => after(go)}>{name}</Button> : name}</li>;
      })}</ul>
    </details>
  );
}

/** Says what a picture shows, right where it is missing. */
function Describe({ src, save, mended }: { src: string; save: (text: string) => Promise<void>; mended: () => void }) {
  const id = useId();
  const [text, write] = useState('');
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  return (
    <form class="panel-describe" onSubmit={(event) => {
      event.preventDefault();
      if (busy || !text.trim()) return;
      wait(true);
      fail('');
      save(text.trim()).then(() => {
        write('');
        mended();
      }, (cause) => fail(messageOf(cause))).finally(() => wait(false));
    }}>
      <img src={src} alt="" />
      <label for={id}>{t('publish.problems.describe')}</label>
      <Input id={id} value={text} maxLength={300} placeholder={t('publish.problems.describeHint')} disabled={busy} onInput={(e) => write(e.currentTarget.value)} />
      <Button type="submit" disabled={busy || !text.trim()}>{busy ? t('publish.problems.saving') : t('publish.problems.save')}</Button>
      {error && <p class="field-error" role="alert">{error}</p>}
    </form>
  );
}

/** One closed line about what is known already. */
function Older({ parts, mend, leave }: { parts: ReturnType<typeof sorted>; mend: Mending; leave: () => void }) {
  const { older, notes } = parts;
  const rows = [...older, ...notes];
  if (!rows.length) return null;
  const line = [
    olderText(older),
    notes.length && t('publish.problems.notes', { count: notes.length }),
  ].filter(Boolean).join(' · ');
  return (
    <details class="panel-older">
      <summary>{line}</summary>
      <ul>{rows.map((f) => (
        <li key={f.code + f.message}><span>{f.message}</span> <Mend finding={f} mend={mend} leave={leave} /></li>
      ))}</ul>
    </details>
  );
}
