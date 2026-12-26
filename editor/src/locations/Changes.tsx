import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { Badge, Empty, Skeleton, type Tone } from '../ui/kit';
import { Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { Screen } from '../ui/Screen';
import { readable } from '../ui/time';
import { t } from '../words';
import { ChangeForm } from './ChangeForm';
import { PagesTitle, type ViewProps } from './HeadOffice';
import { inWords, live, read, type Change } from './model';
import { Places } from './Where';

const STATES: Record<Change['state'], [string, Tone]> = {
  few: [t('locations.Changes.few'), 'plan'], planned: [t('locations.Changes.planned'), 'plan'], online: [t('locations.Changes.online'), 'good'],
  ended: [t('locations.Changes.ended'), 'plain'], back: [t('locations.Changes.back'), 'plain'],
};
const when = (local: string) => local.replace('T', ' ');

/** Everything head office changed for many, with a way back for each. */
export function Changes(props: ViewProps) {
  const { siteId, all, reload, websites } = props;
  const list = useLoaded((signal) => read<{ changes: Change[] }>(siteId, '/changes', signal), [siteId]);
  const [making, make] = useState(false);
  const [trying, tryFirst] = useState(false);
  const [busy, wait] = useState('');
  const may = can('publish');
  const run = async (id: string, method: string, rest: string, body?: unknown, said?: string) => {
    wait(id);
    try {
      if ((await live(siteId, method, rest, body)) !== undefined && said) announce(said);
      list.reload();
      reload();
    } catch (cause) {
      announce(messageOf(cause));
    } finally {
      wait('');
    }
  };
  const save = (change: Change, next: Partial<Change>, said: string) => {
    const { title, act, where, few, from, until } = { ...change, ...next };
    void run(change.id, 'PUT', '/changes/' + change.id, { title, act, where, few, from, until }, said);
  };
  const template = all.collection?.template;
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
              return (
                <li key={change.id} class="loc-card">
                  <div class="loc-head"><strong>{change.title}</strong> <Badge tone={tone}>{name}</Badge></div>
                  <p>{inWords(change.where, all.groups, all.rows)}{!over && <> · {t('locations.Changes.progress', { live: change.live, of: change.of })}</>}</p>
                  {!over && <progress max={change.of || 1} value={change.live} aria-label={t('locations.Changes.progress', { live: change.live, of: change.of })} />}
                  <small>
                    {change.by ? t('locations.Changes.by', { by: change.by, at: readable(change.at) }) : readable(change.at)}
                    {change.from && ' · ' + t('locations.Changes.from', { at: when(change.from) })}
                    {change.until && ' · ' + t('locations.Changes.until', { at: when(change.until) })}
                  </small>
                  {!over && change.own > 0 && 'mode' in change.act && change.act.mode === 'keep' && <p>{t('locations.Changes.own', { count: change.own })}</p>}
                  {may && change.state !== 'back' && (
                    <div class="loc-row">
                      {change.few && <Button variant="primary" disabled={!!busy} onClick={() => save(change, { few: null }, t('locations.Changes.everywhere_done'))}>{t('locations.Changes.everywhere')}</Button>}
                      {!over && change.own > 0 && 'mode' in change.act && change.act.mode === 'keep' && (
                        <Button disabled={!!busy} onClick={() => save(change, { act: { ...change.act, mode: 'replace' } as Change['act'] }, t('locations.Changes.replaced'))}>{t('locations.Changes.replace')}</Button>
                      )}
                      <Button disabled={!!busy} onClick={() => void run(change.id, 'DELETE', '/changes/' + change.id, undefined, t('locations.Changes.taken'))}>{busy === change.id ? t('locations.Changes.working') : t('locations.Changes.take_back')}</Button>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      {making && <ChangeForm siteId={siteId} all={all} close={() => make(false)} done={() => { make(false); list.reload(); reload(); }} />}
      {trying && <Trial rows={all.rows} close={() => tryFirst(false)} start={(few) => { tryFirst(false); void run('trial', 'PUT', '/trial', { few }, t('locations.Changes.trial_begun')); }} />}
      {websites}
    </Screen>
  );
}

function Trial({ rows, close, start }: { rows: ViewProps['all']['rows']; close: () => void; start: (few: string[]) => void }) {
  const [few, pick] = useState<string[]>([]);
  return (
    <Dialog title={t('locations.Changes.try')} onDismiss={close}>
      <form class="stack" onSubmit={(event) => { event.preventDefault(); start(few); }}>
        <p>{t('locations.Changes.try_help')}</p>
        <Places rows={rows.filter(({ state }) => state !== 'draft')} value={few} onChange={pick} label={t('locations.ChangeForm.few_which')} />
        <div class="confirm-actions">
          <Button onClick={close}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={!few.length}>{t('locations.ChangeForm.publish', { count: few.length })}</Button>
        </div>
      </form>
    </Dialog>
  );
}
