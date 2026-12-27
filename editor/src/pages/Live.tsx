import { pageName } from './pageName';
import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { Button, Close, Dialog, Select } from '../ui/controls';
import { withApproval } from './approvals';
import { messageOf } from '../api/message';
import { can, everywhere } from '../state/role';
import { endsPlan } from '../publish/plan';
import { loadZone, plannedText } from '../publish/siteZone';
import { putBack, tell, useWent } from '../publish/went';
import { PartsLeft } from '../publish/PartsLeft';
import { deployLine, frontLine, livePage, makeHome, readStatus, rebuild, type LivePage, type Status } from './liveApi';
import { Problem } from '../ui/loaded';
import { t } from '../words';

const SEEN = 'gesso:seen-failure';
const HIDE_AFTER = 15_000;

/**
 * Tells whether visitors see the latest version: right after publishing, and
 * whenever a rebuild in the background takes long or fails.
 */
export function Live() {
  const went = useWent();
  const result = went?.done;
  const [status, setStatus] = useState<Status>();
  const [busy, wait] = useState(false);
  const [copied, copy] = useState('');
  const [fixed, fix] = useState(false);
  const [seen, see] = useState(() => sessionStorage.getItem(SEEN));
  const [front, setFront] = useState('');
  const [backing, setBacking] = useState(false);
  const [refused, refuse] = useState('');
  const card = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setFront('');
    refuse('');
    if (went?.what !== 'offline' || went.subject.kind !== 'page' || went.subject.layout || went.subject.part) return;
    let gone = false;
    void livePage(went.subject.id).then(page => { if (!gone) setFront(frontLine(page)); }, () => {});
    return () => { gone = true; };
  }, [went]);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    async function poll() {
      let next: Status | undefined;
      if (!document.hidden) next = await readStatus().catch(() => undefined);
      if (gone) return;
      if (next) setStatus(next);
      const active = next?.state === 'building' || next?.deploy?.state === 'running';
      timer = setTimeout(poll, active ? 1500 : 15_000);
    }
    copy('');
    void poll();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [went]);

  // The answer to the publish request is as good as a status until the next poll.
  // What became of a draft has nothing to do with the live site.
  const said = went?.said;
  const state = said ? 'ok' : status?.state ?? result?.staticExport ?? 'ok';
  const error = status ? status.error : result?.error;
  const waits = went?.done?.hostGetsItAt;
  // A host that never got anything has no status yet.
  const deploy = said ? '' : deployLine(status?.deploy ?? (waits && waits > Date.now() ? { state: 'outdated', kind: '', dueAt: waits } : null));
  const deployFailed = !said && status?.deploy?.state === 'failed';
  const failed = state === 'failed';
  const problem = String(failed ? status?.failedSince ?? status?.finishedAt : status?.deploy?.at);
  const news = failed || deployFailed ? seen !== problem : state === 'building' || status?.deploy?.state === 'running';
  const repaired = fixed && state === 'ok';
  const done = (!!went || repaired) && state === 'ok' && !backing && (!status?.deploy || !deploy || status?.deploy?.state === 'outdated');

  useEffect(() => {
    if (!done) return;
    const timer = setInterval(() => {
      if (!card.current?.matches(':hover, :focus-within')) dismiss();
    }, HIDE_AFTER);
    return () => clearInterval(timer);
  }, [done, went]);

  // On a phone the card lies over the end of every menu.
  useEffect(() => {
    if (!went || failed || !matchMedia('(max-width: 760px)').matches) return;
    const opens = ({ target }: Event) => {
      if (!card.current?.contains(target as Element) && (target as Element).closest?.('[aria-expanded], [aria-haspopup]')) dismiss();
    };
    document.addEventListener('click', opens);
    return () => document.removeEventListener('click', opens);
  }, [went, failed]);

  function dismiss() {
    fix(false);
    if (failed || deployFailed) {
      sessionStorage.setItem(SEEN, problem);
      see(problem);
    }
    tell(undefined);
  }
  async function back(work: () => Promise<void>) {
    setBacking(true);
    refuse('');
    try {
      await work();
    } catch (cause) {
      refuse(messageOf(cause));
    } finally {
      setBacking(false);
      // The button is gone. The keyboard stays with what is said now.
      requestAnimationFrame(() => card.current?.querySelector<HTMLElement>('a, button')?.focus());
    }
  }
  async function retry() {
    wait(true);
    try {
      setStatus(await rebuild());
      fix(true);
    } catch (cause) {
      setStatus({ ...status!, state: 'failed', error: messageOf(cause) });
    } finally {
      wait(false);
    }
  }
  if (!went && !news && !repaired) return null;
  const link = result?.path && (result.url ?? new URL(result.path, location.origin).href);
  const title = said ? said.title : failed
    ? t('pages.Live.the_live_site_was_not')
    : state === 'building'
      ? t('pages.Live.updating_the_live_site')
      : !went
        ? deployFailed ? t('pages.Live.the_site_was_not_sent')
          : deploy ? t('pages.Live.sending_the_site_to_your') : t('pages.Live.the_live_site_is_up')
        : went.what === 'planned' ? t('publish.said.planned', { when: plannedText(went.at!, true) })
        : went.what === 'back' ? t('publish.said.isBack')
        : went.what === 'offline' ? t('pages.Live.is_off_the_site', { name: went.subject.name })
        : went.menu ? (went.subject.kind === 'item' && went.list ? t('publish.said.listInMenu', { list: went.list }) : t('publish.said.inMenu')) : t('publish.said.published');
  const line = said ? said.line : !went || failed ? ''
    : went.what === 'online' && went.subject.layout ? t('publish.said.design')
    : went.what === 'online' && went.subject.part ? went.unseen ? t('publish.said.partUnseen') : t('publish.said.part')
    : went.what === 'back' ? [
      t('publish.said.inDraft'),
      went.plan?.again && t('publish.said.again', { when: plannedText(went.plan.publishAt, true) }),
      went.plan && !went.plan.again && t('publish.said.planOver', { when: plannedText(went.plan.publishAt, true) }),
      went.noticesLeft && t('publish.said.left'),
    ].filter(Boolean).join(' ')
    : went.what === 'offline' ? went.subject.layout ? t('publish.said.offlineDesign') : front || t('publish.said.offline')
    : '';
  // Everything that points at a page from outside needs the address first.
  const homeless = went?.what === 'online' && !!result?.path && !result.url && (!!result.onlyHere || can('manageSettings'));
  const tone = failed || (!went && deployFailed) ? 'failed' : state === 'building' || (!went && deploy) ? 'building' : 'ok';
  return <div class="live-card" ref={card} data-state={tone}
    role={failed ? 'alert' : 'status'}>
    <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="10" />
      <path d={tone === 'failed' ? 'M12 7v6M12 16.5v.5' : tone === 'building' ? 'M12 7v5l3 2' : 'M7.5 12.5l3 3 6-6.5'} />
    </svg>
    <div>
      <strong>{title}</strong>
      {failed
        ? <p>{status?.partly ? t('pages.Live.partly', { error }) : t('pages.Live.your_changes_are_saved_visitors', { error })}{status?.again && ' ' + t('pages.Live.again')}</p>
        : state === 'building'
          ? <p>{t('pages.Live.you_can_keep_working_this')}</p>
          : line && <p>{line}</p>}
      {!failed && !!went?.older && <p><Button variant="ghost" onClick={() => { const { look } = went; dismiss(); look?.(); }}>{went.older}</Button></p>}
      {homeless && <p class="live-address">{result?.onlyHere
        ? <>{t('publish.said.onlyHere')} <a href="https://docs.gessocms.com/run/internet/" target="_blank" rel="noopener noreferrer">{t('pages.start.to_internet')}</a></>
        : <>{t('publish.said.noAddress')} <a href="?tab=Site%20settings">{t('publish.said.addAddress')}</a></>}</p>}
      {!failed && !!went?.parts?.length && <p><PartsLeft parts={went.parts} /></p>}
      {!!went?.list && !went.menu && everywhere() && can('publish') && <p><a href="?tab=Navigation">{t('publish.said.toMenu', { list: went.list })}</a></p>}
      {deploy && <p class={status?.deploy?.state === 'running' ? '' : 'attention'}>{deploy}</p>}
      {refused && <Problem>{refused}</Problem>}
      <div class="live-actions">
        {failed && <Button variant="primary" disabled={busy} onClick={retry}>{busy ? t('pages.Live.trying') : t('pages.Live.try_again')}</Button>}
        {went?.undo && <Button onClick={() => { went.undo!(); dismiss(); }}>{t('pages.Live.undo')}</Button>}
        {!failed && link && <a class="g-button" href={link} target="_blank" rel="noopener">{t('publish.said.view')}</a>}
        {!failed && link && went?.what === 'online' && (
          <Button variant="ghost" class="live-copy" onClick={() => navigator.clipboard.writeText(link).then(() => copy(t('pages.Live.copied')), () => copy(t('pages.Live.copy_it_from_the_page')))}>
            {copied || t('pages.Live.copy_link')}
          </Button>
        )}
        {!failed && went?.what === 'online' && result?.canPutBack && (
          <Button class="live-back" disabled={backing} onClick={() => void back(() => putBack(went))}>{backing ? t('publish.said.backing') : t('publish.said.back')}</Button>
        )}
        {!failed && went?.what === 'back' && went.subject.backToLive && can('edit') && (
          <Button disabled={backing} onClick={() => void back(() => went.subject.backToLive!())}>{t('versions.history.back')}</Button>
        )}
      </div>
    </div>
    <Close label={t('pages.Live.dismiss')} onClick={dismiss} />
  </div>;
}

export { livePage } from './liveApi';

type Action = 'unpublish' | 'trash';
/** Go on, and end this plan. */
export interface Go {
  plan?: string;
}

interface LeaveProps {
  page: LivePage;
  action: Action;
  siteId?: string | null;
  name?: string;
  answer: (go: Go | undefined) => void;
}

function LeaveSite({ page, action, siteId, name, answer }: LeaveProps) {
  const [next, choose] = useState(page.pages[0]?.id ?? '');
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const verb = action === 'trash' ? t('pages.Live.move_to_trash') : t('pages.Live.unpublish');
  async function go() {
    wait(true);
    try {
      const change = siteId ? { siteId, kind: 'page.home' as const, targetId: next } : null;
      // While the new home page waits for an approval, this one has to stay.
      const on = !next || await withApproval('publish', change, headers => makeHome(next, headers));
      answer(on ? { plan: page.plan?.publishAt } : undefined);
    } catch (cause) {
      fail(messageOf(cause));
      wait(false);
    }
  }
  const what = page.home ? t('pages.Live.your_home_page') : name ? `“${name}”` : t('pages.Live.this_page');
  return <Dialog class="leave-home" title={action === 'trash' ? t('pages.Live.move_to_the_trash', { what }) : t('pages.Live.unpublish_2', { what })} onDismiss={() => answer(undefined)}>
    {!page.path ? null : !page.home ? <p>
      {t('pages.Live.visitors_see_this_page_at', { path: page.path })}
    </p> : page.pages.length ? <>
      <p>{t('pages.Live.this_page_is_the_front')}</p>
      <label>{t('pages.Live.new_home_page')}
        <Select value={next} disabled={busy} onChange={e => choose(e.currentTarget.value)}>
          {page.pages.map(p => <option key={p.id} value={p.id}>{pageName(p, page.pages, (each) => each.title)}</option>)}
          <option value="">{t('pages.Live.none_show_a_list_of')}</option>
        </Select>
      </label>
      {next && <p>{t('pages.Live.its_current_address_keeps_working')}</p>}
    </> : <p>{t('pages.Live.it_is_the_only_live')}</p>}
    {page.plan && <p>{endsPlan(page.plan)}</p>}
    {error && <Problem>{error}</Problem>}
    <div class="confirm-actions">
      <Button disabled={busy} onClick={() => answer(undefined)}>{t('pages.Live.keep_it')}</Button>
      <Button variant="danger" disabled={busy} onClick={go}>{busy ? t('pages.Live.one_moment') : verb}</Button>
    </div>
  </Dialog>;
}

/**
 * Ask before a page goes offline. For the home page, which would leave
 * visitors without a front page, also offer another one. Resolves to nothing
 * when it stays.
 */
export async function leave(id: string, action: Action, siteId?: string | null, name?: string): Promise<Go | undefined> {
  const page = await livePage(id);
  if (page.plan) await loadZone();
  if (!page.path && !page.plan && action === 'trash') return {};
  if (!page.home && !page.plan && action === 'unpublish') return confirm(t('pages.Live.unpublish_this_page_its_draft')) ? {} : undefined;
  const box = document.body.appendChild(document.createElement('div'));
  const answer = await new Promise<Go | undefined>(resolve =>
    render(<LeaveSite page={page} action={action} siteId={siteId} name={name} answer={resolve} />, box));
  render(null, box);
  box.remove();
  return answer;
}
