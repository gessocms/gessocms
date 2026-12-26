import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { AddressPrompt } from '../pages/Address';
import { AlsoDrafts } from '../publish/AlsoDrafts';
import { along, asks, chosenAtFirst, rememberLeft, worstOf, type Checks } from '../publish/checks';
import { othersText } from '../publish/others';
import { endsPlan } from '../publish/plan';
import type { With } from '../publish/subject';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { follow } from '../ui/route';
import { checksFor, fetchAgain, getJob, publishPage, publishRest, type Job, type Report } from './api';
import { count, linkTo, listOf, oldAddress } from './logic';
import { Problem } from '../ui/loaded';
import { t } from '../words';

function Row({ title, children, action }: { title: string; children: ComponentChildren; action?: ComponentChildren }) {
  return <li><div><h3>{title}</h3><p>{children}</p></div>{action}</li>;
}

type Hidden = NonNullable<Job['next']>['hidden'][number];
const named = ({ path }: Hidden) => (path ? t('imports.NextSteps.the_page', { path }) : t('imports.NextSteps.the_start_page'));

/** The page leads on to other drafts, so they can go out in the same step. */
function Together({ page, checks, publish, close }: { page: Hidden; checks: Checks; publish: (what: With) => void; close: () => void }) {
  const { drafts, waiting, plan } = checks;
  const [also, choose] = useState<ReadonlySet<string>>(() => chosenAtFirst(drafts));
  return <Dialog title={t('imports.NextSteps.publish', { page: named(page) })} class="import-dialog" onDismiss={close}>
    {waiting.length > 0 && <p>{t('publish.others.title')} {othersText(waiting)}.</p>}
    {plan && <p>{endsPlan(plan)}</p>}
    <AlsoDrafts drafts={drafts} chosen={also} choose={choose} />
    <div class="confirm-actions">
      <Button onClick={close}>{t('imports.NextSteps.cancel')}</Button>
      <Button variant="primary" disabled={worstOf(drafts, also) === 'stop'} onClick={() => {
        rememberLeft(drafts, also);
        publish({ seen: checks.seen, also: along(drafts, also) });
      }}>{t('imports.NextSteps.publish_2')}</Button>
    </div>
  </Dialog>;
}

/** What is still to do for a site that is as good as the old one, each with the button that does it. */
export function NextSteps({ job, report, siteId, changed }: { job: Job; report: Report; siteId: string; changed: (job: Job) => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const [address, keep] = useState('');
  const [asking, ask] = useState<{ page: Hidden; checks: Checks }>();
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
  const goLive = (page: Hidden, what: With) => act(async (id) => {
    await publishPage(page.id, what);
    return getJob(id);
  });
  async function look(page: Hidden) {
    wait(true);
    fail('');
    try {
      const checks = await checksFor(page.id);
      if (asks(checks.drafts) || checks.waiting.length || checks.plan) ask({ page, checks });
      else await goLive(page, { seen: checks.seen });
    } catch (cause) {
      fail(messageOf(cause));
    }
    wait(false);
  }
  const { failed = 0, away = 0 } = job.progress.find((p) => p.step === 'file') ?? {};
  const { menu } = report;
  const steps: ComponentChildren[] = [];
  if (address) steps.push(<Row key="address" title={t('imports.NextSteps.the_public_address_is_set')}>{t('imports.NextSteps.search_engines_feeds_and_shared', { address })}</Row>);
  else if (next.needs_address) {
    steps.push(<li key="address" class="import-address"><AddressPrompt siteId={siteId} owner={can('manageSettings')} suggested={oldAddress(report.site_url)}
      note={t('imports.NextSteps.without_it_there_is_no') + (oldAddress(report.site_url) ? t('imports.NextSteps.keep_this_one_if_the') : '')}
      saved={(site) => keep(site.publicUrl ?? '')} /></li>);
  }
  if (failed > away) {
    steps.push(<Row key="broken" title={t('imports.NextSteps.broken', { count: failed - away })}>
      {t('imports.NextSteps.broken_in_export')}
    </Row>);
  }
  if (away) {
    steps.push(<Row key="files" title={t('imports.NextSteps.missing', { files: count(away, t('imports.NextSteps.file_is'), t('imports.NextSteps.files_are')) })}
      action={job.can.fetch_again && <Button disabled={busy} onClick={() => void act(fetchAgain)}>{t('imports.NextSteps.try_again')}</Button>}>
      {job.can.fetch_again ? t('imports.NextSteps.the_old_site_did_not', { value: away === 1 ? t('imports.NextSteps.it') : t('imports.NextSteps.them'), value2: away === 1 ? t('imports.NextSteps.it_goes_where_it_belongs') : t('imports.NextSteps.they_go_where_they_belong') })
        : t('imports.NextSteps.the_export_is_not_on')}
    </Row>);
  }
  for (const page of next.hidden) {
    const may = can('publish') && !next.needs_approval;
    steps.push(<Row key={page.id} title={t('imports.NextSteps.publish_3', { page: named(page) })}
      action={may ? <Button disabled={busy} onClick={() => void look(page)}>{t('imports.NextSteps.publish_it')}</Button> : undefined}>
      <a href={linkTo('page', page.id)}>{page.title || t('imports.NextSteps.untitled')}</a> {t('imports.NextSteps.is_a_draft_of_this', { value: page.path ? t('imports.NextSteps.visitors_find_no_list_of') : t('imports.NextSteps.visitors_have_nothing_to_start') })}
      {!may && ` ${next.needs_approval ? t('imports.NextSteps.this_site_asks_for_approval') : t('imports.NextSteps.ask_somebody_who_may_publish')}`}
    </Row>);
  }
  if (next.drafts) {
    const what = t('imports.NextSteps.public_or_planned_at_the', { drafts: count(next.drafts, t('imports.NextSteps.entry_or_page_was'), t('imports.NextSteps.entries_and_pages_were')) });
    const may = job.can.publish && can('publish');
    steps.push(<Row key="drafts" title={t('imports.NextSteps.put_the_drafts_online')}
      action={may && <Button disabled={busy} onClick={() => void act(publishRest)}>{next.drafts === 1 ? t('imports.NextSteps.publish_it') : t('imports.NextSteps.publish_all', { drafts: next.drafts.toLocaleString() })}</Button>}>
      {what}. {may ? t('imports.NextSteps.they_keep_their_dates') : next.needs_approval ? t('imports.NextSteps.this_site_asks_for_approval_2')
        : can('publish') ? t('imports.NextSteps.publish_them_from_their_lists') : t('imports.NextSteps.ask_somebody_who_may_publish')}
    </Row>);
  }
  if (next.planned) {
    steps.push(<Row key="planned" title={t('imports.NextSteps.online_by', { planned: count(next.planned, t('imports.NextSteps.entry_goes'), t('imports.NextSteps.entries_go')), value: next.planned === 1 ? t('imports.NextSteps.itself') : t('imports.NextSteps.themselves') })}
      action={<a href="?tab=Calendar" onClick={follow}>{t('imports.NextSteps.open_the_calendar')}</a>}>{t('imports.NextSteps.on_the_day_that_was')}</Row>);
  }
  if (next.locations) {
    steps.push(<Row key="locations" title={t('imports.NextSteps.look_at_the_locations')} action={<a href="?tab=Locations" onClick={follow}>{t('imports.NextSteps.open_the_locations')}</a>}>
      {t('imports.NextSteps.what_each_offers', { locations: count(next.locations, t('imports.Moved.location'), t('imports.Moved.locations_2')) })}
    </Row>);
  }
  if (menu) {
    const names = menu.links.filter((link) => !link.depth).map((link) => link.label);
    steps.push(<Row key="menu" title={t('imports.NextSteps.look_at_the_menu')} action={<a href="?tab=Navigation" onClick={follow}>{t('imports.NextSteps.open_the_menu')}</a>}>
      {t('imports.NextSteps.it_leads_to', { value: listOf(names.length > 6 ? [...names.slice(0, 5), t('imports.NextSteps.more', { value: names.length - 5 })] : names) })}
      {menu.left_out.length > 0 && t('imports.NextSteps.nowhere_here_so_not_in', { left_out: listOf(menu.left_out.slice(0, 5)), value: menu.left_out.length === 1 ? t('imports.NextSteps.leads') : t('imports.NextSteps.lead'), value2: menu.left_out.length === 1 ? t('imports.NextSteps.it_is') : t('imports.NextSteps.they_are') })}
    </Row>);
  } else if (!next.has_menu) {
    steps.push(<Row key="menu" title={t('imports.NextSteps.add_a_menu')} action={<a href="?tab=Navigation" onClick={follow}>{t('imports.NextSteps.open_the_menu')}</a>}>{t('imports.NextSteps.visitors_have_no_way_yet')}</Row>);
  }
  if (!steps.length) return null;
  return <section class="settings-section" aria-labelledby="import-next">
    <h2 id="import-next">{t('imports.NextSteps.what_to_do_next')}</h2>
    {error && <Problem>{error}</Problem>}
    <ol class="import-next">{steps}</ol>
    {asking && <Together {...asking} close={() => ask(undefined)} publish={(what) => {
      ask(undefined);
      void goLive(asking.page, what);
    }} />}
  </section>;
}
