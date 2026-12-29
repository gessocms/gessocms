import { render, type ComponentChildren, type RefObject } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { toLocal, toUtc } from '../collections/zones';
import { withApproval } from '../pages/approvals';
import { dayAfter, tomorrowIn } from '../pages/plans';
import { can, everywhere } from '../state/role';
import type { Standing } from '../state/types';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { useUnsaved, useUnsavedInside } from '../ui/unsaved';
import { checksOf, type Belongs } from './checks';
import { laterTitle } from './moreLater';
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

/** An end date that somebody has typed and not saved. The button that publishes saves it as well. */
export interface TypedEnd {
  /** Whether it can be saved when all of this goes online then, or now. If not, it says so in the field. */
  fits: (starts?: string) => boolean;
  save: () => Promise<boolean>;
}

/** The dialog below opens before its fields are there. Then the first one takes the focus from the button that closes it. */
function useFirst(field: RefObject<HTMLElement | null>, there: boolean) {
  useEffect(() => {
    const head = field.current?.closest('dialog')?.querySelector('.g-dialog__header');
    if (there && head?.contains(document.activeElement)) field.current!.focus();
  }, [there]);
}

/** The day on which visitors stop seeing it. */
function EndDate({ kind, id, siteId, standing, starts, changed, hold }: {
  kind: 'page' | 'item'; id: string; siteId?: string; standing: Standing;
  /** When it goes online by itself. */
  starts?: string | null;
  changed: () => void; hold?: (typed?: TypedEnd) => void;
}) {
  const path = `/${kind}s/${encodeURIComponent(id)}`;
  const { value, error, reload, set } = useLoaded(async (signal) => {
    const [end] = await Promise.all([request<End | null>(path + '/end', { signal }), loadZone()]);
    return { end };
  }, [path, standing.endsAt ?? '']);
  const [day, choose] = useState('');
  /** The day that was sent for review from here. */
  const [asked, sent] = useState('');
  const [busy, wait] = useState(false);
  const errors = useFieldErrors({ endAt: 'end_at' });
  const field = useRef<HTMLInputElement>(null);
  const typed = useRef<TypedEnd | undefined>(undefined);
  useUnsaved(!!day);
  useFirst(field, !!value);
  useEffect(() => {
    hold?.(day ? { fits: (then) => typed.current!.fits(then), save: () => typed.current!.save() } : undefined);
    return () => hold?.();
  }, [!day]);
  if (error) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton label={t('publish.Later.loading')} lines={2} />;
  const { end } = value;
  const zone = siteZone();
  const waits = end?.status === 'pending' ? end : undefined;
  const local = day || toLocal(waits?.endAt ?? '', zone) || (starts && Date.parse(starts) > Date.now() ? dayAfter(starts, zone) : tomorrowIn(zone));
  const point = () => {
    const outside = field.current?.closest('details');
    if (outside) outside.open = true;
    field.current?.focus();
  };
  const check = (then?: string) => {
    const at = toUtc(local, zone);
    if (!at || !(Date.parse(at) > Date.now())) throw fieldProblem('end_at', t('publish.Later.choose_a_time_that_is'));
    if (then && Date.parse(at) <= Date.parse(then)) throw fieldProblem('end_at', t('publish.Later.it_goes_online_after_that'));
    return at;
  };
  const save = async () => {
    const body = { endAt: check(), known: waits?.endAt ?? null };
    const change = siteId ? { siteId, kind: `${kind}.end` as const, targetId: id, change: body, sent: () => { choose(''); sent(body.endAt); } } : null;
    return (await withApproval('publish', change, (headers) => request<End>(path + '/end', { method: 'POST', body, headers })))?.value;
  };
  const run = async (work: () => Promise<End | null | undefined>, told = true) => {
    wait(true);
    errors.clear();
    try {
      const next = await work();
      if (next === undefined) return false;
      choose('');
      set({ end: next });
      if (told) changed();
      return true;
    } catch (cause) {
      errors.fail(cause);
      reload();
      return false;
    } finally {
      wait(false);
    }
  };
  typed.current = {
    fits: (then) => {
      try {
        errors.clear();
        check(then);
        return true;
      } catch (cause) {
        errors.fail(cause);
        point();
        return false;
      }
    },
    save: async () => {
      const done = await run(save, false);
      if (!done) requestAnimationFrame(point);
      return done;
    },
  };
  return (
    <form onSubmit={(event) => {
      event.preventDefault();
      void run(save);
    }}>
      {waits && <p role="status">{t('publish.Later.goes_offline', { endAt: plannedText(waits.endAt, true), by: waits.by && !waits.you && <>{t('publish.Later.chosen_by')} <bdi>{waits.by}</bdi></> })}</p>}
      {asked && <p role="status">{t('publish.Later.sent_for_review', { endAt: plannedText(asked, true) })}</p>}
      {end?.status === 'failed' && <p class="attention" role="status">{t('publish.Later.it_did_not_go_offline', { endAt: plannedText(end.endAt, true), reason: end.reason })}</p>}
      <label>{t('publish.Later.goes_offline_2', { zone: zonePlace(zone) })}
        <Input ref={field} type="datetime-local" value={local} disabled={busy} onInput={(event) => choose(event.currentTarget.value)} {...errors.at('end_at')} />
      </label>
      {errors.note('end_at')}
      {errors.rest()}
      <div class="later-does">
        <Button type="submit" disabled={busy || (!!waits && !day)}>{waits ? t('publish.Later.change_the_day') : t('publish.Later.take_it_offline_then')}</Button>
        {waits && can('publish') && <Button variant="ghost" disabled={busy} onClick={() => void run(() => request(`${path}/end?known=${encodeURIComponent(waits.endAt)}`, { method: 'DELETE' }).then(() => null))}>{t('publish.Later.leave_it_online')}</Button>}
      </div>
    </form>
  );
}

/** Put something into a release that is not online yet, or into a new one. */
export function PutIn({ siteId, entries, put, before, about, said }: {
  siteId: string;
  /** What the server is sent. */
  entries: () => unknown;
  /** It is in. */
  put: () => void;
  before?: () => Promise<void>;
  about?: string;
  /** What to say afterwards about more than one, with the link to the release and what was left out. */
  said?: (release: ComponentChildren, left: string[]) => ComponentChildren;
}) {
  const [left, leave] = useState<string[]>([]);
  const { value, error, reload } = useLoaded((signal) => listReleases(siteId, signal), [siteId]);
  const [into, choose] = useState<string>();
  const [name, write] = useState('');
  const [busy, wait] = useState(false);
  const [done, say] = useState<Pick<Listed, 'id' | 'name'>>();
  const [problem, fail] = useState('');
  const first = useRef<(HTMLSelectElement & HTMLInputElement) | null>(null);
  // The end date comes before it, for whoever may choose one.
  useFirst(first, !!value && !can('edit'));
  if (done) {
    const a = <a href={releaseUrl(done.id)}><bdi>{done.name}</bdi></a>;
    return said ? <div role="status">{said(a, left)}</div> : <p role="status">{t('publish.Later.it_is_in_now_visitors', { a })}</p>;
  }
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
        const now = await request<{ left?: string[] }>(releasePath(release.id) + '/entries', { method: 'POST', body: entries() });
        leave(now.left ?? []);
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
          <Select ref={first} value={at} disabled={busy} onChange={(event) => choose(event.currentTarget.value)}>
            {open.map((one) => <option key={one.id} value={one.id}>{one.name}</option>)}
            <option value="">{t('publish.Later.a_new_one')}</option>
          </Select>
        </label>
      )}
      {!at && (
        <label>{t('publish.Later.name_of_the_new_release')}
          <Input ref={open.length ? undefined : first} required maxLength={100} value={name} disabled={busy} placeholder={t('publish.Later.spring_campaign')} onInput={(event) => write(event.currentTarget.value)} />
        </label>
      )}
      <small>{t('publish.Later.everything_in_a_release_is')}</small>
      {problem && <Problem>{problem}</Problem>}
      <Button type="submit" disabled={busy || (!at && !name.trim())}>{t('publish.Later.put_it_in')}</Button>
    </form>
  );
}

/** What else can be planned for a page or an item: the day it goes offline, and a release that it goes online with. */
export function Later({ kind, id, siteId, standing, release, starts, flush, changed, hold }: {
  kind: 'page' | 'item';
  id: string;
  siteId?: string;
  standing: Standing;
  /** The release that it waits in. */
  release?: Belongs | null;
  /** When it goes online by itself, as far as this is chosen. */
  starts?: string | null;
  flush: () => Promise<void>;
  changed: () => void;
  /** Told about an end date that is typed and not saved. */
  hold?: (typed?: TypedEnd) => void;
}) {
  const [what, choose] = useState<'draft' | 'offline'>('draft');
  const waits = !standing.public || standing.pending !== 'none';
  const held = release?.id ?? standing.releaseId;
  return (
    <div class="later">
      {can('edit') && <section>
        <h3>{t('publish.Later.end_date')}</h3>
        <EndDate kind={kind} id={id} siteId={siteId} standing={standing} starts={starts ?? release?.publishAt ?? standing.goesLiveAt} changed={changed} hold={hold} />
      </section>}
      {can('edit') && everywhere() && siteId && <section>
        <h3>{t('publish.Later.release')}</h3>
        {held ? <p>{t('publish.Later.it_goes_online_with_a')} <a href={releaseUrl(held)}>{t('publish.Later.open_the_release')}</a></p> : <>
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

/** Rows that were ticked in a list go into one release. */
export function TickedDialog({ siteId, items, ids, close }: Ticked & { close: (done: boolean) => void }) {
  const [chosen, choose] = useState<string[]>();
  const [error, fail] = useState('');
  const [done, finish] = useState(false);
  const { mayClose } = useUnsavedInside();
  useEffect(() => {
    ids().then(choose, (cause: unknown) => fail(messageOf(cause)));
  }, []);
  const most = 100;
  return (
    <Dialog title={t('publish.Later.put_items_in_a_release', { items })} class="later-dialog put-in" onDismiss={() => mayClose() && close(done)}>
      {error ? <Problem>{error}</Problem> : !chosen ? <Skeleton label={t('publish.Later.loading')} lines={2} />
        : chosen.length > most ? <p>{t('publish.Later.at_most', { most })}</p>
        : <PutIn siteId={siteId} entries={() => ({ ticked: chosen })} put={() => finish(true)} said={(a, left) => <>
          <p>{t('publish.Later.they_are_in', { a, count: chosen.length - left.length })}</p>
          {left.length > 0 && <><p>{t('publish.Later.left_out')}</p><ul class="later-left">{left.map((why) => <li key={why}>{why}</li>)}</ul></>}
        </>} />}
    </Dialog>
  );
}

export function openTicked({ closed, ...about }: Ticked & { closed: (done: boolean) => void }): void {
  const place = document.body.appendChild(document.createElement('div'));
  render(<TickedDialog {...about} close={(done) => {
    render(null, place);
    place.remove();
    closed(done);
  }} />, place);
}

export interface Ticked {
  siteId: string;
  /** Such as `3 posts`. */
  items: string;
  ids: () => Promise<string[]>;
}

/** What the dialog is about. */
export interface Ahead {
  kind: 'page' | 'item';
  id: string;
  siteId?: string;
  title: string;
  /** Resolves once the server has every edit. */
  flush: () => Promise<void>;
  changed: () => void;
}

/** The same in a dialog of its own, for something that is online and has nothing to publish. */
export function openLater(about: Ahead): void {
  const place = document.body.appendChild(document.createElement('div'));
  const close = () => {
    render(null, place);
    place.remove();
  };
  render(<LaterDialog {...about} close={close} />, place);
}

export function LaterDialog({ close, title, changed, ...about }: Ahead & { close: () => void }) {
  const { kind, id, flush } = about;
  const { value, error, reload } = useLoaded(async (signal) => {
    await flush();
    return checksOf(kind, id, signal);
  }, [kind, id]);
  const { mayClose } = useUnsavedInside();
  return (
    <Dialog title={laterTitle()} class="later-dialog" onDismiss={() => mayClose() && close()}>
      <p><bdi>{title}</bdi></p>
      {error ? <LoadError retry={reload}>{error}</LoadError> : !value ? <Skeleton label={t('publish.Later.loading')} lines={4} />
        : <Later {...about} standing={value.standing} release={value.release} changed={() => {
          changed();
          reload();
        }} />}
    </Dialog>
  );
}
