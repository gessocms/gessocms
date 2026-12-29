import type { ComponentChildren } from 'preact';
import { useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { messageFrom, send } from '../auth/send';
import { isRecord } from '../state/guards';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { readable } from '../ui/time';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { LANGUAGE } from '../words/speak';
import { detailText, eventName, subjectName } from './auditLogic';
import { downloadBackup, formatBytes, type Backup, type Nightly as NightlyBackups } from './backupsApi';
import { refusal, useProof } from './ownerProof';
import './host.css';
import type { News, NoBackup } from './hostParts';
import { t } from '../words';

const FAILED = t('pages.Host.that_didnt_work_try_again');

interface Flags { readOnly: boolean; offline: boolean; message: string }
type Switch = Flags & { host: Flags | null };

/** Nobody can change anything, or visitors get no site. */
export function SiteSwitch() {
  const { value, error, reload, set } = useLoaded(() => request<Switch>('/switch'), []);
  const [draft, change] = useState<Flags>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState('');
  const [notice, setNotice] = useState('');
  const now = draft ?? value;
  const dirty = !!draft && !!value && (draft.readOnly !== value.readOnly || draft.offline !== value.offline || draft.message !== value.message);
  useUnsaved(dirty);
  if (!now || !value) return error ? <LoadError retry={reload}>{t('pages.Host.this_part_couldnt_be_loaded')}</LoadError> : null;
  const edit = (part: Partial<Flags>) => {
    setNotice('');
    setFailed('');
    change({ readOnly: now.readOnly, offline: now.offline, message: now.message, ...part });
  };
  const save = async () => {
    setBusy(true);
    setFailed('');
    try {
      set(await request<Switch>('/switch', { method: 'PUT', body: { readOnly: now.readOnly, offline: now.offline, message: now.message.trim() } }));
      change(undefined);
      setNotice(t('pages.Host.saved_it_applies_right_away'));
    } catch (cause) {
      setFailed(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  return <form class="settings-card" onSubmit={(e) => { e.preventDefault(); void save(); }}>
    <h2>{t('pages.Host.close_the_site_for_a')}</h2>
    <p>{t('pages.Host.for_moving_to_another_server')}</p>
    <label class="check"><input type="checkbox" checked={now.readOnly} disabled={busy} onChange={(e) => edit({ readOnly: e.currentTarget.checked })} /> {t('pages.Host.nobody_can_change_anything')}</label>
    {now.readOnly && <p>{t('pages.Host.forms_on_the_site_take')}</p>}
    <label class="check"><input type="checkbox" checked={now.offline} disabled={busy} onChange={(e) => edit({ offline: e.currentTarget.checked })} /> {t('pages.Host.visitors_see_a_notice_instead')}</label>
    <label>{t('pages.Host.notice')}
      <Input maxLength={200} value={now.message} disabled={busy} placeholder={t('pages.Host.we_are_back_on_monday')} onInput={(e) => edit({ message: e.currentTarget.value })} />
      <small>{t('pages.Host.visitors_read_it_and_so')}</small>
    </label>
    {value.host && <p>{t('pages.Host.whoever_runs_this_server_has')}</p>}
    <div class="settings-actions">
      <Button type="submit" variant="primary" disabled={busy || !dirty}>{t('pages.Host.save')}</Button>
      {failed && <Problem>{failed}</Problem>}
      {notice && <span role="status">{notice}</span>}
    </div>
  </form>;
}

interface Updating {
  on: boolean;
  /** Owners may. */
  maySwitch: boolean;
  feed: string;
  version: string;
  newest: string | null;
  problem: 'missing' | 'unreachable' | 'unreadable' | null;
  news: { newer: string | null; security: boolean; readAt: number | null } | null;
}

const HOW_TO_UPDATE = 'https://docs.gessocms.com/run/update/';
const isOut = ({ newer, security }: News) => (security ? t('pages.Host.fix_out', { version: newer }) : t('pages.Host.version_out', { version: newer }));

/** The line on Home. */
export function NewVersion({ news }: { news?: News }) {
  return news ? <section class="home-asks home-asks--line" aria-label={t('pages.Host.new_versions')}>
    <div class="home-ask">
      <p>{isOut(news)}</p>
      <a class="g-button" href={HOW_TO_UPDATE}>{t('pages.Host.how_to_update')}</a>
    </div>
  </section> : null;
}

/** The line on Home about work that is in no backup. */
export function OldBackup({ backup }: { backup?: NoBackup }) {
  if (!backup) return null;
  const { problem, lastAt } = backup;
  return <section class="home-asks home-asks--line" aria-label={t('pages.settingsTabs.backups')}>
    <div class="home-ask">
      <p>{problem === 'space' ? t('pages.Host.no_backup_disk_full') : problem ? t('pages.Host.no_backup_failed') : t('pages.Host.changes_in_no_backup')}{' '}
        {lastAt ? t('pages.Host.last_backup', { when: readable(lastAt) }) : t('pages.Host.no_backup_at_all')}</p>
      <a class="g-button" href="?tab=Backups">{t('pages.Host.to_the_backups')}</a>
    </div>
  </section>;
}

/** All of them at once, and a proof that it is an owner who asks. */
function DeleteNights({ done, close }: { done: (now: NightlyBackups) => void; close: () => void }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState('');
  const proof = useProof();
  const remove = async () => {
    setBusy(true);
    setFailed('');
    try {
      done(await request<NightlyBackups>('/backups/nightly/delete', { method: 'POST', body: await proof.prove() }));
    } catch (cause) {
      setFailed(refusal(cause));
      setBusy(false);
    }
  };
  return <Dialog title={t('pages.Host.delete_the_nights_ask')} onDismiss={() => { if (!busy) close(); }}>
    <form class="settings-fields owner-proof" onSubmit={(e) => { e.preventDefault(); void remove(); }}>
      <p>{t('pages.Host.what_stays_without_nights')}</p>
      {proof.field}
      {failed && <Problem>{failed}</Problem>}
      <div class="settings-actions">
        <Button disabled={busy} onClick={close}>{t('pages.Host.cancel')}</Button>
        <Button type="submit" variant="danger" disabled={busy}>{busy ? t('pages.Host.please_wait') : t('pages.Host.delete_them')}</Button>
      </div>
    </form>
  </Dialog>;
}

/** The backups that the server makes by itself: how, how much room they take, and the switch. */
export function Nightly({ nightly, made: refresh }: { nightly?: NightlyBackups; made?: () => void }) {
  const [now, set] = useState(nightly!);
  const [busy, setBusy] = useState(false);
  const [asking, ask] = useState(false);
  const [failed, setFailed] = useState('');
  const turn = async (on: boolean) => {
    setBusy(true);
    setFailed('');
    try {
      set(await request<NightlyBackups>('/backups/nightly', { method: 'PUT', body: { on } }));
    } catch (cause) {
      setFailed(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  return <section class="settings-card">
    <h2>{t('pages.Host.every_night')}</h2>
    <label class="check"><input type="checkbox" checked={now.on} disabled={busy || now.held} onChange={(e) => void turn(e.currentTarget.checked)} /> {t('pages.Host.make_one_at_night')}</label>
    {now.held && <p>{t('pages.Host.no_nights_on_this_server')}</p>}
    {now.on && now.problem && <Problem>{now.problem === 'space' ? t('pages.Host.no_backup_disk_full') : t('pages.Host.no_backup_failed')} {t('pages.Host.tries_the_next_night')}</Problem>}
    {now.on && <p>{t('pages.Host.how_many_nights')}</p>}
    {now.withoutPictures && <p><strong>{t('pages.Host.nights_without_pictures')}</strong></p>}
    {!now.held && <p>{t('pages.Host.keep_one_elsewhere')}</p>}
    {!!now.bytes && <p>{t('pages.Host.nights_take', { size: formatBytes(now.bytes) })}</p>}
    {failed && <Problem>{failed}</Problem>}
    {!now.on && now.bytes !== 0 && <div class="settings-actions"><Button disabled={busy} onClick={() => ask(true)}>{t('pages.Host.delete_the_nights')}</Button></div>}
    {asking && <DeleteNights close={() => ask(false)} done={(next) => { ask(false); set(next); refresh?.(); }} />}
  </section>;
}

/** What the last look found, in one sentence. */
function found({ news, newest, problem }: Updating): string {
  if (news?.newer) return isOut(news as News);
  if (news?.readAt) return newest ? t('pages.Host.you_have_the_newest') : t('pages.Host.no_release_yet');
  return problem === 'missing' ? t('pages.Host.no_release_yet') : '';
}

/** Hear of new versions: a look once a day, or the address for a feed reader. */
export function Updates() {
  const { value, error, reload, set } = useLoaded(() => request<Updating>('/updates'), []);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState('');
  if (!value) return error ? <LoadError retry={reload}>{t('pages.Host.this_part_couldnt_be_loaded')}</LoadError> : null;
  const save = async (on: boolean) => {
    setBusy(true);
    setFailed('');
    try {
      set(await request<Updating>('/updates', { method: 'PUT', body: { on } }));
    } catch (cause) {
      setFailed(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  const { news, problem } = value;
  return <section class="settings-card">
    <h2>{t('pages.Host.new_versions')}</h2>
    <p>{t('pages.Host.this_is_version', { version: value.version })}</p>
    <label class="check"><input type="checkbox" checked={value.on} disabled={busy || !value.maySwitch} onChange={(e) => void save(e.currentTarget.checked)} /> {t('pages.Host.look_once_a_day')}</label>
    <p>{t('pages.Host.it_asks_github')}{!value.maySwitch && <> {t('pages.Host.only_an_owner_can_switch')}</>}</p>
    <div role="status">
      {busy && <p>{t('pages.Host.please_wait')}</p>}
      {!busy && value.on && <>
        {found(value) && <p><strong>{found(value)}</strong> {news?.newer && <a href={HOW_TO_UPDATE}>{t('pages.Host.how_to_update')}</a>}</p>}
        {problem && problem !== 'missing' && <p>{t('pages.Host.no_answer_from_github')}</p>}
        {news?.readAt ? <p>{t('pages.Host.last_looked', { when: readable(news.readAt) })}</p> : null}
      </>}
    </div>
    {failed && <Problem>{failed}</Problem>}
    <p>{t('pages.Host.or_put_this_into_a')} <a href={value.feed}>{value.feed}</a></p>
  </section>;
}

interface Visit {
  id: string; name: string; reason: string; level: 'look' | 'change'; madeBy: string | null; createdAt: number;
  until: number; openedAt: number | null; endedAt: number | null; person: string | null;
}
interface Did { id: number; at: number; event: string; subject: string | null; label: string | null; detail: string | null; edits?: number; since?: number | null }

type Unit = 'hour' | 'day' | 'month' | 'year';
/** A number of hours or days, as this language writes it. */
const lasting = (n: number, unit: Unit) => new Intl.NumberFormat(LANGUAGE, { style: 'unit', unit, unitDisplay: 'long' }).format(n);

const HOURS: [hours: number, n: number, unit: Unit][] = [[1, 1, 'hour'], [4, 4, 'hour'], [24, 1, 'day'], [72, 3, 'day'], [168, 7, 'day']];

/** What somebody from support looked at and changed. */
function WhatTheyDid({ person }: { person: string }) {
  const { value, error, reload } = useLoaded(() => request<{ entries: Did[]; nextBefore: number | null }>('/audit?actor=' + encodeURIComponent(person)), [person]);
  if (error) return <LoadError retry={reload}>{t('pages.Host.this_part_couldnt_be_loaded')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.Host.loading')} />;
  return <>
    <ul class="visit-log">{value.entries.map((one) => <li key={one.id}>
      <time dateTime={new Date(one.at).toISOString()}>{readable(one.at)}</time> {eventName(one.event)} <strong>{subjectName(one as never)}</strong> {detailText(one as never)}
    </li>)}</ul>
    {value.nextBefore !== null && <p>{t('pages.Host.the_rest_is_in_activity')}</p>}
  </>;
}

/** Something that is shown a single time, with a way to take it along. */
function Once({ label, value, copy, taken, children }: { label: string; value: string; copy: string; taken?: () => void; children?: ComponentChildren }) {
  const [said, say] = useState('');
  const took = () => { say(t('pages.Host.copied')); taken?.(); };
  return <div class="settings-secret">
    <Input readOnly aria-label={label} value={value} onFocus={(e) => e.currentTarget.select()} onCopy={took} />
    <div class="settings-actions">
      <Button variant="primary" onClick={() => void navigator.clipboard.writeText(value).then(took, () => say(t('pages.Host.select_it_and_copy_it')))}>{copy}</Button>
      {children}
      {said && <span role="status">{said}</span>}
    </div>
  </div>;
}

/** Let one named person in for a limited time. */
export function SupportDoor() {
  const { value, error, reload } = useLoaded(async () => {
    const data = await send('/support', 'GET', FAILED);
    return (Array.isArray(data.visits) ? data.visits : []) as Visit[];
  }, []);
  const [open, setOpen] = useState(false);
  const [level, setLevel] = useState<Visit['level']>('look');
  const [hours, setHours] = useState(4);
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState(false);
  const [shown, show] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(!!link && !copied, SHOWN_ONCE);
  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setNotice('');
    errors.clear();
    try {
      await action();
      reload();
    } catch (cause) {
      errors.fail(new Error(messageFrom(cause, FAILED)));
    } finally {
      setBusy(false);
    }
  };
  const make = (form: HTMLFormElement) => {
    const data = new FormData(form);
    void run(async () => {
      const made = await send('/support', 'POST', FAILED, { name: String(data.get('name')).trim(), reason: String(data.get('reason')).trim(), level, hours });
      setLink(`${location.origin}/editor/?support#${String(made.token)}`);
      setCopied(false);
      setOpen(false);
    });
  };
  if (!value) return error ? <LoadError retry={reload}>{t('pages.Host.this_part_couldnt_be_loaded')}</LoadError> : null;
  const state = (v: Visit) => v.endedAt ? t('pages.Host.ended', { endedAt: readable(v.endedAt) }) : v.openedAt ? t('pages.Host.came_in_until', { openedAt: readable(v.openedAt), until: readable(v.until) })
    : t('pages.Host.link_not_used_yet_works', { until: readable(v.until) });
  return <section class="support-door">
    <h2>{t('pages.Host.access_for_support')}</h2>
    <p>{t('pages.Host.let_somebody_who_helps_you')}</p>
    {link && <>
      <p>{t('pages.Host.send_this_link_to_that')}</p>
      <Once label={t('pages.Host.link_for_support')} value={link} copy={t('pages.Host.copy_link')} taken={() => setCopied(true)}>
        <Button onClick={() => { if (mayClose()) setLink(''); }}>{t('pages.Host.done')}</Button>
      </Once>
    </>}
    {!open && !link && <p><Button disabled={busy} onClick={() => setOpen(true)}>{t('pages.Host.let_somebody_in')}</Button></p>}
    {open && <form class="settings-card" onSubmit={(e) => { e.preventDefault(); make(e.currentTarget); }}>
      <label>{t('pages.Host.name_of_the_person')}<Input name="name" required maxLength={60} autocomplete="off" disabled={busy} {...errors.at('name')} />{errors.note('name')}</label>
      <label>{t('pages.Host.what_they_come_for')}<Input name="reason" required maxLength={200} autocomplete="off" disabled={busy} {...errors.at('reason')} />{errors.note('reason')}</label>
      <label>{t('pages.Host.they_can')}<Select value={level} disabled={busy} onChange={(e) => setLevel(e.currentTarget.value === 'change' ? 'change' : 'look')}>
        <option value="look">{t('pages.Host.look_and_change_nothing')}</option>
        <option value="change">{t('pages.Host.change_and_publish_pages_and')}</option>
      </Select></label>
      <label>{t('pages.Host.for')}<Select value={String(hours)} disabled={busy} onChange={(e) => setHours(Number(e.currentTarget.value))}>
        {HOURS.map(([hours, n, unit]) => <option key={hours} value={hours}>{lasting(n, unit)}</option>)}
      </Select></label>
      <div class="settings-actions">
        <Button type="submit" variant="primary" disabled={busy}>{t('pages.Host.make_a_link')}</Button>
        <Button disabled={busy} onClick={() => setOpen(false)}>{t('pages.Host.cancel')}</Button>
      </div>
    </form>}
    {errors.rest()}
    {notice && <p role="status">{notice}</p>}
    {value.map((v) => <div class="visit" key={v.id}>
      <div class="settings-row">
        <div><strong>{v.name}</strong> <span>{v.reason}</span><small>{v.level === 'change' ? t('pages.Host.can_change_pages_and_the') : t('pages.Host.can_only_look')}. {state(v)}.</small></div>
        <div class="settings-actions">
          {v.person && <Button aria-expanded={shown === v.id} onClick={() => show(shown === v.id ? '' : v.id)}>{t('pages.Host.what_they_did')}</Button>}
          {!v.endedAt && <Button variant="danger" disabled={busy} aria-label={t('pages.Host.end_access_for', { name: v.name })} onClick={() => void run(async () => {
            await send('/support/' + encodeURIComponent(v.id), 'DELETE', FAILED);
            setNotice(t('pages.Host.access_ended'));
          })}>{t('pages.Host.end_now')}</Button>}
        </div>
      </div>
      {shown === v.id && v.person && <WhatTheyDid person={v.person} />}
    </div>)}
  </section>;
}

const DAYS: [days: number, n: number, unit: Unit][] = [[90, 3, 'month'], [180, 6, 'month'], [365, 1, 'year'], [730, 2, 'year'], [1825, 5, 'year']];

/** How long the log goes back. */
export function KeepLog() {
  const { value, error, reload, set } = useLoaded(() => request<{ days: number | null }>('/audit/keep'), []);
  const [asked, ask] = useState<number | null>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState('');
  if (!value) return error ? <LoadError retry={reload}>{t('pages.Host.this_part_couldnt_be_loaded')}</LoadError> : null;
  const save = async (days: number | null) => {
    ask(undefined);
    setBusy(true);
    setFailed('');
    try {
      set(await request<{ days: number | null }>('/audit/keep', { method: 'PUT', body: { days } }));
    } catch (cause) {
      setFailed(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  const named = (days: number) => {
    const [, n, unit] = DAYS.find(([each]) => each === days) ?? [days, days, 'day' as const];
    return lasting(n, unit);
  };
  const known = value.days === null || DAYS.some(([n]) => n === value.days);
  return <div class="settings-row">
    <label class="keep-log">{t('pages.Host.keep_entries')}
      <Select value={String(value.days ?? '')} disabled={busy} onChange={(e) => {
        const next = Number(e.currentTarget.value) || null;
        e.currentTarget.value = String(value.days ?? '');
        if (next !== null && next < (value.days ?? Infinity)) ask(next);
        else void save(next);
      }}>
        <option value="">{t('pages.Host.forever')}</option>
        {!known && <option value={value.days!}>{named(value.days!)}</option>}
        {DAYS.map(([days]) => <option key={days} value={days}>{named(days)}</option>)}
      </Select>
    </label>
    {failed && <Problem>{failed}</Problem>}
    {typeof asked === 'number' && <Dialog title={t('pages.Host.delete_older_entries')} onDismiss={() => ask(undefined)}>
      <p>{t('pages.Host.entries_older_than_are_deleted', { asked: named(asked) })}</p>
      <div class="confirm-actions">
        <Button onClick={() => ask(undefined)}>{t('pages.Host.cancel')}</Button>
        <Button variant="danger" onClick={() => void save(asked)}>{t('pages.Host.delete_older_entries_2')}</Button>
      </div>
    </Dialog>}
  </div>;
}

/** A backup that another server can read whole, and the way to delete everything. */
export function MoreBackups({ made: refresh }: { made?: () => void }) {
  const [open, setOpen] = useState<'' | 'key' | 'erase'>('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [token, setToken] = useState('');
  const [packing, setPacking] = useState(false);
  const [name, setName] = useState('');
  const proof = useProof();
  const form = useRef<HTMLFormElement>(null);
  const run = async (action: () => Promise<void>) => {
    if (form.current && !form.current.reportValidity()) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
      proof.forget();
      setOpen('');
    } catch (cause) {
      setError(refusal(cause));
    } finally {
      setBusy(false);
    }
  };
  const close = () => { if (!busy) { setOpen(''); setError(''); setName(''); proof.forget(); } };
  if (token) return <Dialog title={t('pages.Host.everything_is_being_deleted')} onDismiss={() => location.assign('/editor/')}>
    <p>{t('pages.Host.the_server_starts_again_empty')}</p>
    <Once label={t('pages.Host.setup_token')} value={token} copy={t('pages.Host.copy_setup_token')} />
    <div class="confirm-actions"><Button onClick={() => location.assign('/editor/')}>{t('pages.Host.open_the_first_screen')}</Button></div>
  </Dialog>;
  return <>
    <section class="settings-card">
      <h2>{t('pages.Host.take_the_content_with_you')}</h2>
      <p>{t('pages.Host.every_page_and_every_item')}</p>
      <div class="settings-actions"><a class="g-button" href="/api/editor/content.zip" onClick={() => setPacking(true)}>{t('pages.Host.download_the_content_zip')}</a></div>
      <p role="status">{packing && t('pages.Host.the_content_is_being_packed')}</p>
    </section>
    <section class="settings-card">
      <h2>{t('pages.Host.move_to_another_server')}</h2>
      <p>{t('pages.Host.make_a_backup_that_another')}</p>
      <p>{t('pages.Host.pages_pictures_people_their_passwords')}</p>
      <div class="settings-actions"><Button disabled={busy} onClick={() => setOpen('key')}>{t('pages.Host.make_a_backup_for_another')}</Button>
        {notice && <span role="status">{notice}</span>}</div>
    </section>
    <section class="settings-card">
      <h2>{t('pages.Host.delete_everything')}</h2>
      <p>{t('pages.Host.deletes_the_site_its_pictures')}</p>
      <div class="settings-actions"><Button variant="danger" disabled={busy} onClick={() => setOpen('erase')}>{t('pages.Host.delete_everything')}</Button></div>
    </section>
    {open && <Dialog title={open === 'key' ? t('pages.Host.make_a_backup_for_another') : t('pages.Host.delete_everything')} onDismiss={close}>
      <form ref={form} class="settings-fields owner-proof" onSubmit={(e) => {
        e.preventDefault();
        void run(async () => {
          const shown = await proof.prove();
          if (open === 'key') {
            const made = await request<Backup>('/backups/with-key', { method: 'POST', body: shown });
            downloadBackup(made.id, made.filename);
            setNotice(t('pages.Host.the_download_has_started_the'));
            refresh?.();
          } else {
            const done = await request<{ setupToken: string }>('/erase', { method: 'POST', body: { name: name.trim(), proof: shown } });
            if (isRecord(done)) setToken(done.setupToken);
          }
        });
      }}>
        {open === 'erase' && <>
          <p>{t('pages.Host.this_cannot_be_undone_download')}</p>
          <label>{t('pages.Host.name_of_the_site')}<Input required value={name} autocomplete="off" disabled={busy} onInput={(e) => setName(e.currentTarget.value)} />
            <small>{t('pages.Host.type_it_as_it_is')}</small></label>
        </>}
        {proof.field}
        {error && <Problem>{error}</Problem>}
        <div class="settings-actions">
          <Button disabled={busy} onClick={close}>{t('pages.Host.cancel')}</Button>
          <Button type="submit" variant={open === 'erase' ? 'danger' : 'primary'} disabled={busy}>{busy ? t('pages.Host.please_wait') : open === 'key' ? t('pages.Host.make_the_backup') : t('pages.Host.delete_everything')}</Button>
        </div>
      </form>
    </Dialog>}
  </>;
}
