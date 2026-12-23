import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { AddressPrompt } from '../pages/Address';
import { AlsoDrafts } from '../collections/AlsoDrafts';
import { asks, chosenAtFirst, rememberLeft, worstOf, type NamedDraft } from '../collections/checks';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { follow } from '../ui/route';
import { draftsOf, fetchAgain, getJob, publishPage, publishRest, type Job, type Report } from './api';
import { count, linkTo, listOf, oldAddress } from './logic';

function Row({ title, children, action }: { title: string; children: ComponentChildren; action?: ComponentChildren }) {
  return <li><div><h3>{title}</h3><p>{children}</p></div>{action}</li>;
}

type Hidden = NonNullable<Job['next']>['hidden'][number];
const named = ({ path }: Hidden) => (path ? `the page /${path}/` : 'the start page');

/** The page leads on to other drafts, so they can go out in the same step. */
function Together({ page, drafts, publish, close }: { page: Hidden; drafts: NamedDraft[]; publish: (also: string[]) => void; close: () => void }) {
  const [also, choose] = useState<ReadonlySet<string>>(() => chosenAtFirst(drafts));
  return <Dialog title={`Publish ${named(page)}?`} class="import-dialog" onDismiss={close}>
    <AlsoDrafts drafts={drafts} chosen={also} choose={choose} />
    <div class="confirm-actions">
      <Button onClick={close}>Cancel</Button>
      <Button variant="primary" disabled={worstOf(drafts, also) === 'stop'} onClick={() => {
        rememberLeft(drafts, also);
        publish([...also]);
      }}>{also.size ? `Publish all ${also.size + 1}` : 'Publish'}</Button>
    </div>
  </Dialog>;
}

/** What is still to do for a site that is as good as the old one, each with the button that does it. */
export function NextSteps({ job, report, siteId, changed }: { job: Job; report: Report; siteId: string; changed: (job: Job) => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const [address, keep] = useState('');
  const [asking, ask] = useState<{ page: Hidden; drafts: NamedDraft[] }>();
  const { next } = job;
  if (!next) return null;
  async function act(action: (id: string) => Promise<Job>) {
    wait(true);
    fail('');
    try {
      const next = await action(job.id);
      changed(next);
      if (next.state !== 'done') scrollTo(0, 0);
    } catch (cause) {
      fail(messageOf(cause));
    }
    wait(false);
  }
  const goLive = (page: Hidden, also: string[] = []) => act(async (id) => {
    await publishPage(page.id, also);
    return getJob(id);
  });
  async function look(page: Hidden) {
    wait(true);
    // Without an answer the page can still go live. The next steps name what is hidden then.
    const drafts = await draftsOf(page.id).catch(() => []);
    if (!asks(drafts)) return goLive(page);
    wait(false);
    ask({ page, drafts });
  }
  const files = job.progress.find((p) => p.step === 'file')?.failed ?? 0;
  const { menu } = report;
  const steps: ComponentChildren[] = [];
  if (address) steps.push(<Row key="address" title="The public address is set">Search engines, feeds and shared links use {address} from now on.</Row>);
  else if (next.needs_address) {
    steps.push(<li key="address" class="import-address"><AddressPrompt siteId={siteId} owner={can('manageSettings')} suggested={oldAddress(report.site_url)}
      note={'Without it there is no feed and no sitemap.' + (oldAddress(report.site_url) ? ' Keep this one if the site takes the place of the old one.' : '')}
      saved={(site) => keep(site.publicUrl ?? '')} /></li>);
  }
  if (files) {
    steps.push(<Row key="files" title={`${count(files, 'file is', 'files are')} missing`}
      action={job.can.fetch_again && <Button disabled={busy} onClick={() => void act(fetchAgain)}>Try again</Button>}>
      {job.can.fetch_again ? `The old site did not hand ${files === 1 ? 'it' : 'them'} out. Once it does, ${files === 1 ? 'it goes where it belongs' : 'they go where they belong'}, and what you have changed since stays.`
        : 'The export is not on the server any more. Upload it again to bring in what is missing, or add the files in Media.'}
    </Row>);
  }
  for (const page of next.hidden) {
    const may = can('publish') && !next.needs_approval;
    steps.push(<Row key={page.id} title={`Publish ${named(page)}`}
      action={may ? <Button disabled={busy} onClick={() => void look(page)}>Publish it</Button> : undefined}>
      <a href={linkTo('page', page.id)}>{page.title || 'Untitled'}</a> is a draft of this site, so {page.path ? 'visitors find no list of what is online now' : 'visitors have nothing to start from'}.
      {!may && ` ${next.needs_approval ? 'This site asks for approval first, so send it for review.' : 'Ask somebody who may publish.'}`}
    </Row>);
  }
  if (next.drafts) {
    const what = `${count(next.drafts, 'entry or page was', 'entries and pages were')} public or planned at the old site`;
    const may = job.can.publish && can('publish');
    steps.push(<Row key="drafts" title="Put the drafts online"
      action={may && <Button disabled={busy} onClick={() => void act(publishRest)}>Publish {next.drafts === 1 ? 'it' : `all ${next.drafts.toLocaleString()}`}</Button>}>
      {what}. {may ? 'They keep their dates.' : next.needs_approval ? 'This site asks for approval first, so send them for review.'
        : can('publish') ? 'Publish them from their lists.' : 'Ask somebody who may publish.'}
    </Row>);
  }
  if (next.planned) {
    steps.push(<Row key="planned" title={`${count(next.planned, 'entry goes', 'entries go')} online by ${next.planned === 1 ? 'itself' : 'themselves'}`}
      action={<a href="?tab=Calendar" onClick={follow}>Open the calendar</a>}>On the day that was planned at the old site.</Row>);
  }
  if (menu) {
    const names = menu.links.filter((link) => !link.depth).map((link) => link.label);
    steps.push(<Row key="menu" title="Look at the menu" action={<a href="?tab=Navigation" onClick={follow}>Open Navigation</a>}>
      It leads to {listOf(names.length > 6 ? [...names.slice(0, 5), `${names.length - 5} more`] : names)}.
      {menu.left_out.length > 0 && ` ${listOf(menu.left_out.slice(0, 5))} ${menu.left_out.length === 1 ? 'leads' : 'lead'} nowhere here, so ${menu.left_out.length === 1 ? 'it is' : 'they are'} not in it.`}
    </Row>);
  } else if (!next.has_menu) {
    steps.push(<Row key="menu" title="Add a menu" action={<a href="?tab=Navigation" onClick={follow}>Open Navigation</a>}>Visitors have no way yet from one page to the next.</Row>);
  }
  if (!steps.length) return null;
  return <section class="settings-section" aria-labelledby="import-next">
    <h2 id="import-next">What to do next</h2>
    {error && <p role="alert">{error}</p>}
    <ol class="import-next">{steps}</ol>
    {asking && <Together {...asking} close={() => ask(undefined)} publish={(also) => {
      ask(undefined);
      void goLive(asking.page, also);
    }} />}
  </section>;
}
