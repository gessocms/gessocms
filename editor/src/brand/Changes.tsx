import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Dialog } from '../ui/controls';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { readable } from '../ui/time';
import { t } from '../words';
import { EVERYWHERE, type Brand, type Change } from './api';

const WHY: Record<Change['open'][number]['why'], string> = {
  invited: t('brand.Changes.not_connected_yet'), starts: t('brand.Changes.its_time_has_not_come'), trouble: t('brand.Changes.could_not_be_put_in'), silent: t('brand.Changes.not_reachable_will_follow'), waits: t('brand.Changes.waits_for_a_click_there'), behind: t('brand.Changes.on_its_way'),
};
/** While locations fetch something, how often to look again. Nothing asks when nothing moves. */
const EVERY_MS = 1500;

/** What was sent, how far it has come, and the way back. */
export function Changes({ api }: { api: Brand }) {
  const { value, error, reload } = useLoaded((signal) => api.get<{ changes: Change[] }>('/changes', signal), [api.base]);
  const [back, setBack] = useState<Change>();
  const [problem, setProblem] = useState('');
  const moving = value?.changes.some((one) => one.open.some(({ why }) => why === 'behind'));
  useEffect(() => {
    if (!moving) return;
    const again = setInterval(() => { if (!document.hidden) reload(); }, EVERY_MS);
    return () => clearInterval(again);
  }, [moving]);
  if (error && !value) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton rows label={t('brand.Changes.loading_changes')} />;
  const run = async (work: () => Promise<unknown>) => {
    setProblem('');
    try {
      await work();
      reload();
    } catch (cause) {
      setProblem(messageOf(cause));
    }
  };
  if (!value.changes.length) return <Empty title={t('locations.Changes.none')}>{t('brand.Changes.what_you_send_to_your')}</Empty>;
  return <div class="brand-part">
    {problem && <Problem>{problem}</Problem>}
    {back && <Dialog title={t('brand.Changes.take_back_question', { title: back.title })} onDismiss={() => setBack(undefined)}>
      <p>{t('brand.Changes.what_comes_back', { count: back.count })}</p>
      <div class="confirm-actions">
        <Button onClick={() => setBack(undefined)}>{t('brand.Changes.cancel')}</Button>
        <Button variant="danger" onClick={() => { setBack(undefined); void run(() => api.post(`/changes/${back.id}/back`)); }}>{t('locations.Changes.take_back')}</Button>
      </div>
    </Dialog>}
    <ul class="settings-list">{value.changes.map((one) => {
      const silent = one.open.filter(({ why }) => why === 'silent').length;
      const failed = one.open.filter(({ why }) => why === 'trouble').length;
      return <li class="settings-card brand-change" key={one.id}>
        <div class="settings-row">
          <div>
            <h2>{one.title || '…'}</h2>
            <p>{readable(one.createdAt)}{one.starts && t('brand.Changes.starts', { starts: one.starts.replace('T', ' ') })}{one.ends && t('brand.Changes.ends', { ends: one.ends.replace('T', ' ') })} {one.takenBackAt && <Badge>{t('locations.Changes.back')}</Badge>}</p>
          </div>
          <div class="settings-actions">
            {!one.all && !one.takenBackAt && <Button onClick={() => void run(() => api.put(`/changes/${one.id}/reach`, { reach: EVERYWHERE }))}>{t('locations.Changes.everywhere')}</Button>}
            {!one.takenBackAt && <Button aria-label={t('brand.Changes.take_back_named', { title: one.title })} onClick={() => setBack(one)}>{t('locations.Changes.take_back')}</Button>}
          </div>
        </div>
        {!!one.count && <>
          <progress max={one.count} value={one.live} aria-label={t('brand.Changes.how_far_has_come', { title: one.title })} />
          <p role="status">{one.takenBackAt ? t('brand.Changes.of_back', { live: one.live, count: one.count }) : t('brand.Changes.of_live', { live: one.live, count: one.count })}
            {!!silent && ', ' + t('brand.Changes.silent', { count: silent })}
            {!!failed && ', ' + t('brand.Changes.failed', { count: failed })}
            {!one.open.length && one.liveAt && ` · ${readable(one.liveAt)}`}</p>
        </>}
        {!!one.open.length && <details>
          <summary>{t('brand.Changes.open', { count: one.open.length })}</summary>
          <ul class="brand-open">{one.open.map((at) => <li key={at.id}><strong>{at.name}</strong> {WHY[at.why]}{at.detail && `: ${at.detail}`}{at.why === 'silent' && at.nextAt && <small> {t('brand.Changes.next_try', { nextAt: readable(at.nextAt) })}</small>}</li>)}</ul>
        </details>}
      </li>;
    })}</ul>
  </div>;
}
