import { pageName } from './pageName';
import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { Button, Dialog, Select } from '../ui/controls';
import type { Outcome } from './api';
import { withApproval } from './approvals';
import { deployLine, frontLine, livePage, makeHome, readStatus, rebuild, type LivePage, type Status } from './liveApi';

/** What the last publish or unpublish did. Without a path the page is offline. */
export type Result = Outcome & { name: string; id: string; /** What happened to an item template, which never has a path. */ template?: 'publish' | 'unpublish' };

const SEEN = 'gesso:seen-failure';
const HIDE_AFTER = 15_000;

/**
 * Tells whether visitors see the latest version: right after publishing, and
 * whenever a rebuild in the background takes long or fails.
 */
export function Live({ result, close }: { result?: Result; close: () => void }) {
  const [status, setStatus] = useState<Status>();
  const [busy, wait] = useState(false);
  const [copied, copy] = useState('');
  const [fixed, fix] = useState(false);
  const [seen, see] = useState(() => sessionStorage.getItem(SEEN));
  const [front, setFront] = useState('');
  const card = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setFront('');
    if (!result || result.path || result.template) return;
    let gone = false;
    void livePage(result.id).then(page => { if (!gone) setFront(frontLine(page)); }, () => {});
    return () => { gone = true; };
  }, [result]);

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
  }, [result]);

  // The answer to the publish request is as good as a status until the next poll.
  const state = status?.state ?? result?.state ?? 'ok';
  const error = status ? status.error : result?.error;
  const deploy = deployLine(status?.deploy ?? null);
  const deployFailed = status?.deploy?.state === 'failed';
  const failed = state === 'failed';
  const problem = String(failed ? status?.finishedAt : status?.deploy?.at);
  const news = failed || deployFailed ? seen !== problem : state === 'building' || status?.deploy?.state === 'running';
  const repaired = fixed && state === 'ok';
  const done = (!!result || repaired) && state === 'ok' && (!deploy || status?.deploy?.state === 'outdated');

  useEffect(() => {
    if (!done) return;
    const timer = setInterval(() => {
      if (!card.current?.matches(':hover, :focus-within')) dismiss();
    }, HIDE_AFTER);
    return () => clearInterval(timer);
  }, [done, result]);

  function dismiss() {
    fix(false);
    if (failed || deployFailed) {
      sessionStorage.setItem(SEEN, problem);
      see(problem);
    }
    close();
  }
  async function retry() {
    wait(true);
    try {
      setStatus(await rebuild());
      fix(true);
    } catch (cause) {
      setStatus({ ...status!, state: 'failed', error: (cause as Error).message });
    } finally {
      wait(false);
    }
  }
  if (!result && !news && !repaired) return null;
  const link = result?.path && (result.url ?? new URL(result.path, location.origin).href);
  const title = failed
    ? 'The live site was not updated'
    : state === 'building'
      ? 'Updating the live site…'
      : !result
        ? deployFailed ? 'The site was not sent to your host'
          : deploy ? 'Sending the site to your host…' : 'The live site is up to date'
        : result.template ? `“${result.name}” is ${result.template === 'publish' ? 'published' : 'offline'}`
        : result.path ? `${result.name} is ${deploy ? 'published' : 'live'}` : `The page “${result.name}” is offline`;
  const tone = failed || (!result && deployFailed) ? 'failed' : state === 'building' || (!result && deploy) ? 'building' : 'ok';
  return <div class="live-card" ref={card} data-state={tone}
    role={failed ? 'alert' : 'status'}>
    <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="10" />
      <path d={tone === 'failed' ? 'M12 7v6M12 16.5v.5' : tone === 'building' ? 'M12 7v5l3 2' : 'M7.5 12.5l3 3 6-6.5'} />
    </svg>
    <div>
      <strong>{title}</strong>
      {failed
        ? <p>{error} Your changes are saved. Visitors still see the previous version.</p>
        : state === 'building'
          ? <p>You can keep working. This takes longer on a large site.</p>
          : link ? <p><a href={link} target="_blank" rel="noopener">{link}</a></p> : (front || templateLine(result)) && <p>{front || templateLine(result)}</p>}
      {deploy && <p class={status?.deploy?.state === 'running' ? '' : 'attention'}>{deploy}</p>}
      <div class="live-actions">
        {failed && <Button variant="primary" disabled={busy} onClick={retry}>{busy ? 'Trying…' : 'Try again'}</Button>}
        {!failed && link && state === 'ok' && <>
          <a class="g-button g-button--primary" href={link} target="_blank" rel="noopener">View page</a>
          <Button onClick={() => navigator.clipboard.writeText(link).then(() => copy('Copied'), () => copy('Copy it from above'))}>
            {copied || 'Copy link'}
          </Button>
        </>}
      </div>
    </div>
    <Button variant="ghost" aria-label="Dismiss" onClick={dismiss}>×</Button>
  </div>;
}

const templateLine = (result?: Result) =>
  !result?.template ? '' : result.template === 'publish'
    ? 'Every item that uses this template shows it now.'
    : 'Its items use the built-in layout until you publish a template again.';

/** Opens the published page, at the address visitors use now. */
export function ViewLive({ id }: { id: string }) {
  const [page, setPage] = useState<LivePage>();
  useEffect(() => {
    void livePage(id).then(setPage, () => {});
  }, [id]);
  const link = page?.url ?? page?.path;
  return link ? <button type="button" onClick={() => open(link, '_blank', 'noopener')}>View live page</button> : null;
}

type Action = 'unpublish' | 'trash';

interface LeaveProps {
  page: LivePage;
  action: Action;
  siteId?: string | null;
  name?: string;
  answer: (go: boolean) => void;
}

function LeaveSite({ page, action, siteId, name, answer }: LeaveProps) {
  const [next, choose] = useState(page.pages[0]?.id ?? '');
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const verb = action === 'trash' ? 'Move to trash' : 'Unpublish';
  async function go() {
    wait(true);
    try {
      const change = siteId ? { siteId, kind: 'page.home' as const, targetId: next } : null;
      // While the new home page waits for an approval, this one has to stay.
      answer(!next || !!await withApproval('publish', change, headers => makeHome(next, headers)));
    } catch (cause) {
      fail((cause as Error).message);
      wait(false);
    }
  }
  const what = page.home ? 'your home page' : name ? `“${name}”` : 'this page';
  return <Dialog class="leave-home" title={action === 'trash' ? `Move ${what} to the trash?` : `Unpublish ${what}?`} onDismiss={() => answer(false)}>
    {!page.home ? <p>
      Visitors see this page at {page.path} now. They will find nothing there from then on, also when they follow a link.
      Restoring it from the trash brings it back as a draft.
    </p> : page.pages.length ? <>
      <p>This page is the front door of your site. Choose what visitors see there instead.</p>
      <label>New home page
        <Select value={next} disabled={busy} onChange={e => choose(e.currentTarget.value)}>
          {page.pages.map(p => <option key={p.id} value={p.id}>{pageName(p, page.pages, (each) => each.title)}</option>)}
          <option value="">None, show a list of all pages</option>
        </Select>
      </label>
      {next && <p>Its current address keeps working and leads to the front page.</p>}
    </> : <p>It is the only live page, so visitors will find no site at all until you publish again.</p>}
    {error && <p role="alert">{error}</p>}
    <div class="confirm-actions">
      <Button disabled={busy} onClick={() => answer(false)}>Keep it</Button>
      <Button variant="danger" disabled={busy} onClick={go}>{busy ? 'One moment…' : verb}</Button>
    </div>
  </Dialog>;
}

/**
 * Ask before a page goes offline. For the home page, which would leave
 * visitors without a front page, also offer another one. Resolves to whether
 * to go on.
 */
export async function leave(id: string, action: Action, siteId?: string | null, name?: string): Promise<boolean> {
  const page = await livePage(id);
  if (!page.path && action === 'trash') return true;
  if (!page.home && action === 'unpublish') return confirm('Unpublish this page? Its draft will stay in the editor.');
  const box = document.body.appendChild(document.createElement('div'));
  const answer = await new Promise<boolean>(resolve =>
    render(<LeaveSite page={page} action={action} siteId={siteId} name={name} answer={resolve} />, box));
  render(null, box);
  box.remove();
  return answer;
}
