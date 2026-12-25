import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { toLocal, toUtc } from '../collections/zones';
import { withApproval } from '../pages/approvals';
import { tomorrowIn } from '../pages/plans';
import { can, everywhere } from '../state/role';
import type { Standing } from '../state/types';
import { Button, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { createRelease, listReleases, releasePath, releaseUrl, type Listed } from './releases';
import { loadZone, plannedText, siteZone, zonePlace } from './siteZone';
import './later.css';
import { t } from '../words';

interface End {
  endAt: string;
  status: 'pending' | 'done' | 'failed';
  reason: string | null;
  by: string | null;
  you: boolean;
}

/** The day on which visitors stop seeing it. */
function EndDate({ path, standing, changed }: { path: string; standing: Standing; changed: () => void }) {
  const { value, error, reload, set } = useLoaded(async (signal) => {
    const [end] = await Promise.all([request<End | null>(path + '/end', { signal }), loadZone()]);
    return { end };
  }, [path, standing.endsAt ?? '']);
  const [day, choose] = useState('');
  const [busy, wait] = useState(false);
  const errors = useFieldErrors({ endAt: 'end_at' });
  if (error) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton label={t('publish.Later.loading')} lines={2} />;
  const { end } = value;
  const zone = siteZone();
  const waits = end?.status === 'pending' ? end : undefined;
  const local = day || toLocal(waits?.endAt ?? '', zone) || tomorrowIn(zone);
  const run = async (work: () => Promise<End | null | undefined>) => {
    wait(true);
    errors.clear();
    try {
      const next = await work();
      if (next === undefined) return;
      choose('');
      set({ end: next });
      changed();
    } catch (cause) {
      errors.fail(cause);
      reload();
    } finally {
      wait(false);
    }
  };
  return (
    <form onSubmit={(event) => {
      event.preventDefault();
      void run(async () => {
        const at = toUtc(local, zone);
        if (!at || !(Date.parse(at) > Date.now())) throw fieldProblem('end_at', t('publish.Later.choose_a_time_that_is'));
        const body = { endAt: at, known: waits?.endAt ?? null };
        return (await withApproval('publish', null, (headers) => request<End>(path + '/end', { method: 'POST', body, headers })))?.value;
      });
    }}>
      {waits && <p role="status">{t('publish.Later.goes_offline', { endAt: plannedText(waits.endAt, true), by: waits.by && !waits.you && <>{t('publish.Later.chosen_by')} <bdi>{waits.by}</bdi></> })}</p>}
      {end?.status === 'failed' && <p class="attention" role="status">{t('publish.Later.it_did_not_go_offline', { endAt: plannedText(end.endAt, true), reason: end.reason })}</p>}
      <label>{t('publish.Later.goes_offline_2', { zone: zonePlace(zone) })}
        <Input type="datetime-local" value={local} disabled={busy} onInput={(event) => choose(event.currentTarget.value)} {...errors.at('end_at')} />
      </label>
      {errors.note('end_at')}
      {errors.rest()}
      <div class="later-does">
        <Button type="submit" disabled={busy || (!!waits && !day)}>{waits ? t('publish.Later.change_the_day') : t('publish.Later.take_it_offline_then')}</Button>
        {waits && <Button variant="ghost" disabled={busy} onClick={() => void run(() => request(`${path}/end?known=${encodeURIComponent(waits.endAt)}`, { method: 'DELETE' }).then(() => null))}>{t('publish.Later.leave_it_online')}</Button>}
      </div>
    </form>
  );
}

/** Put something into a release that is not online yet, or into a new one. */
export function PutIn({ siteId, entries, put, before, about }: {
  siteId: string;
  /** What the server is sent. */
  entries: () => unknown;
  /** It is in. */
  put: () => void;
  before?: () => Promise<void>;
  about?: string;
}) {
  const { value, error, reload } = useLoaded((signal) => listReleases(siteId, signal), [siteId]);
  const [into, choose] = useState<string>();
  const [name, write] = useState('');
  const [busy, wait] = useState(false);
  const [done, say] = useState<Pick<Listed, 'id' | 'name'>>();
  const [problem, fail] = useState('');
  if (done) return <p role="status">{t('publish.Later.it_is_in_now_visitors', { a: <a href={releaseUrl(done.id)}><bdi>{done.name}</bdi></a> })}</p>;
  if (error) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton label={t('publish.Later.loading')} lines={2} />;
  const open = value.releases.filter(({ state }) => state === 'open');
  const at = into ?? open[0]?.id ?? '';
  return (
    <form onSubmit={(event) => {
      event.preventDefault();
      wait(true);
      fail('');
      (async () => {
        await before?.();
        const release = at ? open.find(({ id }) => id === at)! : await createRelease(siteId, name.trim());
        // A second try does not make a second release.
        if (!at) {
          reload();
          choose(release.id);
        }
        await request(releasePath(release.id) + '/entries', { method: 'POST', body: entries() });
        say(release);
        put();
      })().catch((cause: unknown) => {
        fail(messageOf(cause));
        wait(false);
      });
    }}>
      {about && <p>{about}</p>}
      {open.length > 0 && (
        <label>{t('publish.Later.release')}
          <Select value={at} disabled={busy} onChange={(event) => choose(event.currentTarget.value)}>
            {open.map((one) => <option key={one.id} value={one.id}>{one.name}</option>)}
            <option value="">{t('publish.Later.a_new_one')}</option>
          </Select>
        </label>
      )}
      {!at && (
        <label>{t('publish.Later.name_of_the_new_release')}
          <Input required maxLength={100} value={name} disabled={busy} placeholder={t('publish.Later.spring_campaign')} onInput={(event) => write(event.currentTarget.value)} />
        </label>
      )}
      <small>{t('publish.Later.everything_in_a_release_is')}</small>
      {problem && <Problem>{problem}</Problem>}
      <Button type="submit" disabled={busy || (!at && !name.trim())}>{t('publish.Later.put_it_in')}</Button>
    </form>
  );
}

/** What else can be planned for a page or an item: the day it goes offline, and a release that it goes online with. */
export function Later({ kind, id, siteId, standing, flush, changed }: {
  kind: 'page' | 'item';
  id: string;
  siteId?: string;
  standing: Standing;
  flush: () => Promise<void>;
  changed: () => void;
}) {
  const [what, choose] = useState<'draft' | 'offline'>('draft');
  const waits = !standing.public || standing.pending !== 'none';
  return (
    <div class="later">
      {can('publish') && <section>
        <h3>{t('publish.Later.end_date')}</h3>
        <EndDate path={`/${kind}s/${encodeURIComponent(id)}`} standing={standing} changed={changed} />
      </section>}
      {can('edit') && everywhere() && siteId && <section>
        <h3>{t('publish.Later.release')}</h3>
        {standing.releaseId ? <p>{t('publish.Later.it_goes_online_with_a')} <a href={releaseUrl(standing.releaseId)}>{t('publish.Later.open_the_release')}</a></p> : <>
          {standing.public && waits && (
            <div class="later-what" role="group" aria-label={t('publish.Later.what_goes_into_the_release')}>
              <label><input type="radio" name="later" checked={what === 'draft'} onChange={() => choose('draft')} /> {t('publish.Later.the_changes_in_the_draft')}</label>
              <label><input type="radio" name="later" checked={what === 'offline'} onChange={() => choose('offline')} /> {t('publish.Later.taking_it_offline')}</label>
            </div>
          )}
          <PutIn siteId={siteId} before={flush} put={changed} about={standing.public && !waits ? t('publish.Later.it_is_online_the_release') : undefined}
            entries={() => (standing.public && (what === 'offline' || !waits) ? { change: { kind: 'unpublish', id } } : { drafts: [id] })} />
        </>}
      </section>}
    </div>
  );
}
