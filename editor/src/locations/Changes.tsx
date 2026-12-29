import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { checksOf, isMoved, sorted } from '../publish/checks';
import { othersText } from '../publish/others';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { Badge, Empty, Skeleton, type Tone } from '../ui/kit';
import { Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { Screen } from '../ui/Screen';
import { readable } from '../ui/time';
import { t } from '../words';
import { request } from '../api/request';
import type { RequestView } from '../pages/requestLogic';
import { go, useSearch } from '../ui/route';
import { viewUrl } from '../pages/views';
import { ChangeForm } from './ChangeForm';
import { PagesTitle, type ViewProps } from './HeadOffice';
import { inWords, live, read, type Change, type NewChange } from './model';
import { byName, clock, said } from './say';
import { Places } from './Where';

const STATES: Record<Change['state'], [string, Tone]> = {
  few: [t('locations.Changes.few'), 'plan'], planned: [t('locations.Changes.planned'), 'plan'], online: [t('locations.Changes.online'), 'good'],
  hidden: [t('locations.Changes.hidden'), 'warn'],
  ended: [t('locations.Changes.ended'), 'plain'], back: [t('locations.Changes.back'), 'plain'],
};

/** Everything head office changed for many, with a way back for each. */
export function Changes(props: ViewProps) {
  const { siteId, all, reload, websites } = props;
  const list = useLoaded((signal) => read<{ changes: Change[] }>(siteId, '/changes', signal), [siteId]);
  const [making, make] = useState<true | (NewChange & { id?: string })>();
  const [trying, tryFirst] = useState(false);
  const [busy, wait] = useState('');
  const may = can('edit');
  const run = async (id: string, method: string, rest: string, body?: unknown, done?: string) => {
    wait(id);
    try {
      if ((await live(siteId, method, rest, body)) !== undefined && done) announce(done);
      list.reload();
      reload();
    } catch (cause) {
      announce(messageOf(cause));
    } finally {
      wait('');
    }
  };
  const save = (change: Change, next: Partial<Change>, done: string) => {
    const { title, act, where, few, from, until } = { ...change, ...next };
    void run(change.id, 'PUT', '/changes/' + change.id, { title, act, where, few, from, until, as_it_is: true }, done);
  };
  const template = all.collection?.template;
  // One that somebody sent for review and that came back, with everything as it was sent.
  const corrects = new URLSearchParams(useSearch()).get('correct');
  const back = useLoaded(async (signal) => (corrects ? request<RequestView>('/reviews/' + encodeURIComponent(corrects), { signal }) : undefined), [corrects]);
  const known = list.value?.changes.some(({ id }) => id === back.value?.targetId);
  const leave = () => void go(viewUrl('changes'));
  return (
    <Screen about={t('locations.Changes.about')} actions={may && (
      <>
        {template && !all.trial && <Button onClick={() => tryFirst(true)}>{t('locations.Changes.try')}</Button>}
        <Button variant="primary" onClick={() => make(true)}>{t('locations.HeadOffice.change')}</Button>
      </>
    )}>
      <PagesTitle of={props} />
      {all.trial && template && (
        <div class="loc-card">
          <p><strong>{t('locations.Changes.trial', { count: all.trial.length })}</strong> {t('locations.Changes.trial_help')}</p>
          <div class="loc-row">
            <a class="g-button" href={'?page=' + encodeURIComponent(template)}>{t('locations.Changes.open')}</a>
            {may && <Button disabled={!!busy} onClick={() => void run('trial', 'DELETE', '/trial', undefined, t('locations.Changes.trial_ended'))}>{t('locations.Changes.trial_end')}</Button>}
          </div>
        </div>
      )}
      {!list.value ? list.error ? <Problem retry={list.reload}>{list.error}</Problem> : <Skeleton rows label={t('locations.Changes.loading')} />
        : list.value.changes.length === 0 ? <Empty title={t('locations.Changes.none')}>{t('locations.Changes.none_help')}</Empty>
        : (
          <ul class="loc-changes">
            {list.value.changes.map((change) => {
              const [name, tone] = STATES[change.state];
              const over = change.state === 'back' || change.state === 'ended';
              /** How far it has come says something once it has begun and changes anything. */
              const counts = change.of > 0 && (change.state === 'few' || change.state === 'online');
              const says = said(change.act, all.fields);
              return (
                <li key={change.id} class="loc-card">
                  <div class="loc-head"><strong>{change.title}</strong> <Badge tone={tone}>{name}</Badge></div>
                  {says.length > 0 && (says.join(' ').length > 200
                    ? <details><summary>{t('locations.Changes.says')}</summary>{says.map((line, n) => <p key={n} class="loc-says">{line}</p>)}</details>
                    : says.filter((line) => line !== change.title).map((line, n) => <p key={n} class="loc-says">{line}</p>))}
                  <p>{inWords(change.where, all.groups, all.rows)}{counts && <> · {t('locations.Changes.progress', { live: change.live, of: change.of })}</>}</p>
                  {change.state === 'hidden' && <p>{t('locations.Changes.hidden_help')}</p>}
                  {counts && change.live < change.of && <progress max={change.of} value={change.live} aria-label={t('locations.Changes.progress', { live: change.live, of: change.of })} />}
                  <small>
                    {change.by ? t('locations.Changes.by', { by: change.by, at: readable(change.at) }) : readable(change.at)}
                    {change.from && ' · ' + t('locations.Changes.from', { at: clock(change.from) })}
                    {change.until && ' · ' + t('locations.Changes.until', { at: clock(change.until) })}
                  </small>
                  {!over && change.own > 0 && 'mode' in change.act && change.act.mode === 'keep' && <p>{t('locations.Changes.own', { count: change.own })}</p>}
                  {may && (over ? change.act.does !== 'same' && (
                    <div class="loc-row"><Button onClick={() => { const { title, act, where } = change; make({ title, act, where }); }}>{t('locations.Changes.again')}</Button></div>
                  ) : (
                    <div class="loc-row">
                      {change.few && <Button variant="primary" disabled={!!busy} onClick={() => save(change, { few: null }, t('locations.Changes.everywhere_done'))}>{t('locations.Changes.everywhere')}</Button>}
                      {!over && change.own > 0 && 'mode' in change.act && change.act.mode === 'keep' && (
                        <Button disabled={!!busy} onClick={() => save(change, { act: { ...change.act, mode: 'replace' } as Change['act'] }, t('locations.Changes.replaced'))}>{t('locations.Changes.replace')}</Button>
                      )}
                      {change.state === 'planned' && <Button disabled={!!busy} onClick={() => make(change)}>{t('locations.Changes.edit')}</Button>}
                      <Button disabled={!!busy} onClick={() => void run(change.id, 'DELETE', '/changes/' + change.id, undefined, t('locations.Changes.taken'))}>{busy === change.id ? t('locations.Changes.working') : t('locations.Changes.take_back')}</Button>
                    </div>
                  ))}
                </li>
              );
            })}
          </ul>
        )}
      {making && <ChangeForm siteId={siteId} all={all} old={making === true ? undefined : making} close={() => make(undefined)} done={() => { make(undefined); list.reload(); reload(); }} />}
      {back.error && <Problem retry={back.reload}>{back.error}</Problem>}
      {corrects && list.value && !!back.value?.change && (
        <ChangeForm key={corrects} siteId={siteId} all={all} corrects={corrects} old={{ ...(back.value.change as NewChange), ...(known && { id: back.value.targetId }) }}
          close={leave} done={() => { leave(); list.reload(); reload(); }} />
      )}
      {trying && template && <Trial siteId={siteId} layout={template} rows={all.rows} close={() => tryFirst(false)} done={() => { tryFirst(false); announce(t('locations.Changes.trial_begun')); list.reload(); reload(); }} />}
      {websites}
    </Screen>
  );
}

/** The draft of the layout may hold what others wrote, so it is shown before it goes online. */
function Trial({ siteId, layout, rows, close, done }: { siteId: string; layout: string; rows: ViewProps['all']['rows']; close: () => void; done: () => void }) {
  const [few, pick] = useState<string[]>([]);
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const checks = useLoaded((signal) => checksOf('page', layout, signal), [layout]);
  const found = checks.value;
  const problems = found && sorted(found);
  useEffect(() => fail(''), [few]);
  const start = async () => {
    wait(true);
    fail('');
    try {
      if ((await live(siteId, 'PUT', '/trial', { few, seen: found!.seen }, { targetId: layout, drafts: [layout], sent: close })) !== undefined) done();
    } catch (cause) {
      fail(messageOf(cause));
      if (isMoved(cause)) checks.reload();
    } finally {
      wait(false);
    }
  };
  return (
    <Dialog title={t('locations.Changes.try')} onDismiss={close}>
      <form class="stack" onSubmit={(event) => { event.preventDefault(); void start(); }}>
        <p>{t('locations.Changes.try_help')}</p>
        {checks.error && <Problem retry={checks.reload}>{checks.error}</Problem>}
        {!!found?.waiting.length && <p class="loc-note"><strong>{t('publish.others.title')}</strong> {othersText(found.waiting)}. <a href={'?page=' + encodeURIComponent(layout)}>{t('locations.Changes.try_look')}</a></p>}
        {!!problems && [...problems.stop, ...problems.look].map(({ code, title, message }) => <p class="loc-warn" key={code + message}><strong>{title}</strong> {message}</p>)}
        <Places rows={byName(rows.filter(({ state }) => state !== 'draft'))} value={few} onChange={pick} label={t('locations.ChangeForm.few_which')} />
        {error && <Problem>{error}</Problem>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !few.length || !found || problems!.stop.length > 0}>{can('publish') ? t('locations.ChangeForm.publish', { count: few.length }) : t('pages.ApprovalDialog.send_for_review')}</Button>
        </div>
      </form>
    </Dialog>
  );
}
