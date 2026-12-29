import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { toLocal, toUtc } from '../collections/zones';
import { createRelease, listReleases, releaseUrl, type Listed } from '../publish/releases';
import { plannedText, siteZone, zonePlace } from '../publish/siteZone';
import { besideIt, stateLine, tone } from '../publish/standing';
import { can, everywhere } from '../state/role';
import type { Standing } from '../state/types';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { follow, go } from '../ui/route';
import { Screen } from '../ui/Screen';
import { plainDay } from '../ui/time';
import { useUnsaved } from '../ui/unsaved';
import { editorHref } from './activity';
import { viewUrl } from './views';
import './calendar.css';
import { t } from '../words';

type Entry = { kind: string; id: string; title: string; standing: Standing };
/** What became of a day that was planned. */
const STATUS = { pending: '', published: t('pages.calendar.status.published'), stale: t('pages.calendar.status.stale'), failed: t('pages.calendar.status.failed') };
const ENDED: Record<string, string> = { pending: t('pages.Calendar.goes_offline'), done: t('pages.Calendar.went_offline'), failed: t('pages.Calendar.did_not_go_offline') };
type Schedule = Entry & { at: number; status: keyof typeof STATUS };
type End = Entry & { at: number; status: string };
type Due = { id: string; name: string; state: 'planned' | 'published'; at: number; count: number };
/** A change of head office for many locations. Its day is changed where it was made. */
type Many = { id: string; title: string; what: 'start' | 'end'; at: number; network?: boolean };
type Online = { kind: string; id: string; title: string; at: number };
/** A release that waits for a review until a day. */
type Wanted = { id: string; name: string; dueOn: string };
type CalendarData = {
  online?: Online[]; moreOnline?: boolean; wanted?: Wanted[];
  schedules: Schedule[]; ends?: End[]; releases?: Due[]; many?: Many[]; approvals: (Entry & { dueOn?: string })[]; ready?: Entry[] };

/** One thing on a day: something goes online or offline, or a whole release does. */
interface Planned {
  what: 'start' | 'end' | 'release' | 'many' | 'online' | 'wanted';
  key: string;
  id: string;
  title: string;
  at: number;
  /** It is still to come, so it can have another day. */
  waits: boolean;
  says: string;
  entry?: Omit<Entry, 'standing'> & { standing?: Standing };
  /** It is about a day and has no time. */
  allDay?: boolean;
}

const dayStart = (day: string) => Date.parse(day + 'T00:00Z');

export function plans({ schedules, ends = [], releases = [], many = [], online = [], approvals, wanted = [] }: CalendarData, zone = 'UTC'): Planned[] {
  const due = (id: string, title: string, day: string, entry?: Entry): Planned =>
    ({ what: 'wanted', key: 'w' + id, id, title, at: startIn(zone, dayStart(day)), waits: false, allDay: true, says: t('pages.calendar.wanted'), entry });
  const all: Planned[] = [
    ...schedules.map((one): Planned => ({ what: 'start', key: 's' + one.id + one.at, id: one.id, title: one.title, at: one.at, waits: one.status === 'pending', says: STATUS[one.status], entry: one })),
    ...ends.map((one): Planned => ({ what: 'end', key: 'e' + one.id, id: one.id, title: one.title, at: one.at, waits: one.status === 'pending', says: ENDED[one.status] ?? '', entry: one })),
    ...releases.map((one): Planned => ({ what: 'release', key: 'r' + one.id, id: one.id, title: one.name, at: one.at, waits: one.state === 'planned',
      says: one.state === 'planned' ? t('pages.calendar.release', { count: one.count }) : t('pages.calendar.released', { count: one.count }) })),
    ...online.map((one): Planned => ({ what: 'online', key: 'o' + one.id, id: one.id, title: one.title, at: one.at, waits: false, says: STATUS.published, entry: one })),
    ...approvals.flatMap((one) => (one.dueOn ? [due(one.id, one.title, one.dueOn, one)] : [])),
    ...wanted.map((one) => due(one.id, one.name, one.dueOn)),
    ...many.map((one): Planned => ({ what: 'many', key: 'm' + one.id + one.what, id: one.id, title: one.title, at: one.at, waits: false,
      says: one.what === 'start' ? t('pages.calendar.many_begins') : t('pages.calendar.many_ends') })),
  ];
  return all.sort((a, b) => a.at - b.at);
}

// Days are those of the site. They are counted in UTC here, where every day has 24 hours.
const text = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(undefined, { timeZone: 'UTC', ...options });
const monthLabel = text({ month: 'long', year: 'numeric' });
const dayLabel = text({ dateStyle: 'full' });
const timeLabel = text({ timeStyle: 'short' });
const weekdayLabel = text({ weekday: 'short' });
/** The day a week begins with where the dates are from, 0 for Sunday. Firefox does not say: the largest countries that begin on Sunday. */
export function weekStart(tag = monthLabel.resolvedOptions().locale): number {
  try {
    const locale = new Intl.Locale(tag) as Intl.Locale & { getWeekInfo?: () => { firstDay: number }; weekInfo?: { firstDay: number } };
    const info = locale.getWeekInfo?.() ?? locale.weekInfo;
    if (info) return info.firstDay % 7;
    return / (US|CA|MX|BR|CO|PE|VE|JP|KR|TW|HK|IN|ID|PH|TH|IL|SA|ZA) /.test(` ${locale.maximize().region} `) ? 0 : 1;
  } catch {
    return 1;
  }
}
const FIRST = weekStart();
const weekdays = Array.from({ length: 7 }, (_, index) => weekdayLabel.format(Date.UTC(2024, 0, 7 + FIRST + index)));
const href = ({ kind, id }: Pick<Entry, 'kind' | 'id'>) => editorHref(id, kind);
const DAY = 86_400_000;
const nameOf = (day: number) => new Date(day).toISOString().slice(0, 10);

/** The day in `zone`, as its midnight in UTC. */
export const dayIn = (zone: string, at: number): number => Date.parse(toLocal(new Date(at).toISOString(), zone).slice(0, 10) + 'T00:00Z');
/** The moment that this day begins in `zone`. */
export const startIn = (zone: string, day: number): number => Date.parse(toUtc(nameOf(day) + 'T00:00', zone));
/** The same time on the clock of `zone`, on another day. */
export const onDay = (zone: string, at: number, day: number): string => toUtc(nameOf(day) + toLocal(new Date(at).toISOString(), zone).slice(10), zone);

type Moved = { at: number; with: { id: string; title: string }[] };
type Mover = (item: Planned, to: string) => Promise<void>;

/** Another day for something, without a mouse. */
function Move({ item, zone, move, close }: { item: Planned; zone: string; move: Mover; close: () => void }) {
  const [to, set] = useState(toLocal(new Date(item.at).toISOString(), zone));
  const [busy, wait] = useState(false);
  const [first] = useState(to);
  useUnsaved(to !== first);
  const errors = useFieldErrors();
  const field = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => field.current?.focus(), []);
  return (
    <form class="publishing-move" onKeyDown={(event) => event.key === 'Escape' && !busy && close()} onSubmit={(event) => {
      event.preventDefault();
      wait(true);
      errors.clear();
      move(item, toUtc(to, zone)).then(close, (cause) => {
        errors.fail(cause);
        wait(false);
      });
    }}>
      <label>{t('pages.Calendar.new_day_and_time', { zone: zonePlace(zone) })}
        <input ref={field} class="g-input" type="datetime-local" required value={to} disabled={busy} onInput={(event) => set(event.currentTarget.value)} {...errors.at('to')} />
      </label>
      {errors.note('to')}
      {errors.rest()}
      <span><Button type="submit" variant="primary" disabled={busy}>{t('pages.Calendar.move_it')}</Button> <Button disabled={busy} onClick={close}>{t('pages.Calendar.cancel')}</Button></span>
    </form>
  );
}

const STATES: Record<string, string> = {
  none: t('pages.Calendar.not_reviewed_yet'), in_review: t('pages.Calendar.waiting_for_review'), changes_requested: t('pages.Calendar.changes_asked_for'), approved: t('pages.Calendar.approved'),
};

/** Releases that are not online yet, and the way to a new one. */
function Releases({ siteId }: { siteId: string }) {
  const [all, set] = useState<Listed[]>();
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  const [name, write] = useState<string>();
  const [busy, wait] = useState(false);
  const { mayClose, done } = useUnsaved(!!name?.trim());
  const errors = useFieldErrors();
  useEffect(() => {
    const stop = new AbortController();
    fail(false);
    listReleases(siteId, stop.signal).then(({ releases }) => stop.signal.aborted || set(releases), () => stop.signal.aborted || fail(true));
    return () => stop.abort();
  }, [siteId, attempt]);
  const waits = all?.filter(({ state }) => state === 'open' || state === 'planned') ?? [];
  const over = all?.filter(({ state }) => state === 'published' || state === 'put_back') ?? [];
  const list = (some: Listed[]) => <ul>{some.map((one) => (
    <li key={one.id}><a href={releaseUrl(one.id)} onClick={follow}>{one.name}</a>
      <small>{t('pages.calendar.release', { count: one.entries })} · {one.state === 'planned' && one.publishAt ? plannedText(one.publishAt)
        : one.state === 'published' ? STATUS.published : one.state === 'put_back' ? t('pages.Calendar.put_back') : STATES[one.review]}</small></li>
  ))}</ul>;
  return (
    <section class="publishing-review">
      <h2>{t('pages.Calendar.releases')}</h2>
      {failed ? <LoadError retry={() => retry((n) => n + 1)}>{t('pages.Calendar.the_releases_did_not_load')}</LoadError>
        : !all ? <Skeleton label={t('pages.calendar.loading')} lines={2} />
        : waits.length ? list(waits) : <p>{t('pages.Calendar.drafts_and_changes_that_are')}</p>}
      {over.length > 0 && <details><summary>{t('pages.Calendar.earlier_releases')}</summary>{list(over)}</details>}
      {all && can('edit') && <Button onClick={() => write('')}>{t('pages.Calendar.new_release')}</Button>}
      {name !== undefined && (
        <Dialog title={t('pages.Calendar.new_release')} onDismiss={() => !busy && mayClose() && write(undefined)}>
          <form onSubmit={(event) => {
            event.preventDefault();
            wait(true);
            errors.clear();
            createRelease(siteId, name.trim()).then(({ id }) => { done(); go(releaseUrl(id)); }, (cause) => {
              errors.fail(cause);
              wait(false);
            });
          }}>
            <label>{t('pages.Calendar.name')}<Input required maxLength={100} value={name} disabled={busy} placeholder={t('pages.Calendar.spring_campaign')} onInput={(event) => write(event.currentTarget.value)} {...errors.at('name')} /></label>
            {errors.note('name')}
            {errors.rest()}
            <div class="confirm-actions"><Button type="submit" variant="primary" disabled={busy || !name.trim()}>{t('pages.Calendar.create')}</Button></div>
          </form>
        </Dialog>
      )}
    </section>
  );
}

export function Calendar({ siteId }: { siteId: string }) {
  const zone = siteZone();
  const today = dayIn(zone, Date.now());
  const [selected, select] = useState(today);
  const [result, setResult] = useState<{ key: string; data?: CalendarData }>();
  const [retry, setRetry] = useState(0);
  const [moving, move] = useState<string>();
  const [held, hold] = useState<Planned>();
  const [over, hover] = useState<number>();
  const [news, tell] = useState<{ line: string; back?: () => void }>();
  const [problem, fail] = useState('');
  const mover = can('publish');
  const again = () => { setResult(undefined); setRetry((value) => value + 1); };
  const date = new Date(selected);
  const [year, month] = [date.getUTCFullYear(), date.getUTCMonth()];
  const first = Date.UTC(year, month, 1);
  const end = Date.UTC(year, month + 1, 1);
  const params = new URLSearchParams({ site: siteId, start: String(startIn(zone, first)), end: String(startIn(zone, end)) });
  const key = params.toString();
  useEffect(() => {
    const controller = new AbortController();
    void fetch('/api/editor/dashboard/calendar?' + key, { signal: controller.signal })
      .then(async response => {
        if (!response.ok) throw new Error();
        const data: CalendarData = await response.json();
        if (!controller.signal.aborted) setResult({ key, data });
      }).catch(() => {
        if (!controller.signal.aborted) setResult({ key });
      });
    return () => controller.abort();
  }, [key, retry]);

  /** What was planned stays as it was. Only its day is another one. */
  const send: Mover = async (item, to) => {
    fail('');
    tell(undefined);
    const done = await request<Moved>(`/sites/${encodeURIComponent(siteId)}/calendar`, { method: 'POST', body: { what: item.what, id: item.id, from: item.at, to } })
      .catch((cause) => { setRetry((value) => value + 1); throw cause; });
    const when = plannedText(done.at, true);
    const line = item.what === 'end' ? t('pages.Calendar.goes_offline_2', { title: item.title, when }) : t('pages.Calendar.goes_online', { title: item.title, when });
    tell({
      line: done.with.length ? line + ' ' + t('pages.calendar.along', { count: done.with.length }) : line,
      back: () => void send({ ...item, at: done.at }, new Date(item.at).toISOString().slice(0, 19) + 'Z').catch((cause) => fail(messageOf(cause))),
    });
    select(dayIn(zone, done.at));
    setRetry((value) => value + 1);
  };
  const drop = (day: number) => {
    const item = held;
    hold(undefined);
    hover(undefined);
    if (!item || day === dayIn(zone, item.at)) return;
    void send(item, onDay(zone, item.at, day)).catch((cause) => fail(messageOf(cause)));
  };

  const current = result?.key === key ? result : undefined;
  const byDay = new Map<number, Planned[]>();
  for (const item of current?.data ? plans(current.data, zone) : []) {
    const day = dayIn(zone, item.at);
    byDay.set(day, [...(byDay.get(day) ?? []), item]);
  }
  const entries = byDay.get(selected) ?? [];
  const days = Math.round((end - first) / DAY);
  const lead = (new Date(first).getUTCDay() - FIRST + 7) % 7;
  const trailing = (7 - (lead + days) % 7) % 7;
  const drags = mover && !!current?.data && [...byDay.values()].some((all) => all.some(({ waits }) => waits));
  return <Screen class="publishing-calendar" title={t('pages.calendar.title')} about={t('pages.calendar.hint', { place: zonePlace(zone) })}>
    <div class="publishing-calendar-layout">
      <div class="publishing-month">
        <div class="publishing-month-controls">
          <h2 aria-live="polite">{monthLabel.format(first)}</h2>
          <div>
            <button class="quiet" type="button" onClick={() => select(today)}>{t('pages.calendar.today')}</button>
            <button class="quiet" type="button" aria-label={t('pages.calendar.before')} onClick={() => select(Date.UTC(year, month - 1, 1))}>‹</button>
            <button class="quiet" type="button" aria-label={t('pages.calendar.after')} onClick={() => select(end)}>›</button>
          </div>
        </div>
        <div class="publishing-grid">
          {weekdays.map((day, index) => <span key={index} class="publishing-weekday">{day}</span>)}
          {Array.from({ length: lead }, (_, index) => <span key={'empty' + index} aria-hidden="true" />)}
          {Array.from({ length: days }, (_, index) => {
            const day = first + index * DAY;
            const all = byDay.get(day) ?? [];
            const count = all.length;
            const takes = !!held && day >= today;
            return <div key={day} class={`publishing-cell${takes && over === day ? ' is-over' : ''}`}
              onDragOver={(event) => { if (takes) { event.preventDefault(); if (over !== day) hover(day); } }}
              onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as globalThis.Node | null)) hover(undefined); }}
              onDrop={(event) => { event.preventDefault(); drop(day); }}
              onClick={() => select(day)}>
              <button type="button" aria-pressed={selected === day}
                aria-current={day === today ? 'date' : undefined}
                aria-label={count ? t('pages.calendar.day', { date: dayLabel.format(day), count }) : dayLabel.format(day)}>
                <span>{index + 1}</span>
              </button>
              {all.slice(0, 2).map(item => <small key={item.key} aria-hidden="true" draggable={mover && item.waits}
                class={(item.what === 'wanted' ? 'wanted' : item.what === 'many' && item.at > Date.now() ? 'scheduled' : item.waits ? (item.what === 'end' ? 'ending' : 'scheduled') : 'past') + (held?.key === item.key ? ' is-moving' : '')}
                onDragStart={(event) => { event.dataTransfer?.setData('text/plain', item.title); hold(item); }}
                onDragEnd={() => { hold(undefined); hover(undefined); }}>{item.title}</small>)}
              {count > 2 && <small aria-hidden="true">+{count - 2}</small>}
            </div>;
          })}
          {Array.from({ length: trailing }, (_, index) => <span key={'tail' + index} aria-hidden="true" />)}
        </div>
        <div class="publishing-news" role="status">
          {news && <p>{news.line} {news.back && <Button variant="ghost" onClick={news.back}>{t('pages.Calendar.undo')}</Button>}</p>}
        </div>
        {problem && <Problem>{problem}</Problem>}
        <section class="publishing-day">
          <h2>{dayLabel.format(selected)}</h2>
          {!current ? <Skeleton label={t('pages.calendar.loading')} lines={2} /> : !current.data ?
            <LoadError retry={again}>{t('pages.calendar.failed')}</LoadError> :
            entries.length ? <ul>{entries.map(item => <li key={item.key}>
              {item.entry ? <a href={href(item.entry) + (item.what === 'wanted' ? '&review=1' : '')}>{item.title}</a> : <a href={item.what === 'many' ? viewUrl('changes') : releaseUrl(item.id)} onClick={follow}>{item.title}</a>}
              {item.entry?.kind === 'part' && <small> {t('publish.things.part')}</small>}
              <span>{!item.allDay && <time dateTime={new Date(item.at).toISOString()}>{timeLabel.format(Date.parse(toLocal(new Date(item.at).toISOString(), zone) + 'Z'))}</time>}
                {item.says && `${item.allDay ? '' : ' · '}${item.says}`}
                {item.entry?.standing && <>{' '}<span class={'state ' + tone(item.entry.standing)}>{stateLine(item.entry.standing)}</span>
                  {item.what === 'start' && besideIt(item.entry.standing).map(label => <span class="state beside" key={label}>{label}</span>)}</>}
                {mover && item.waits && moving !== item.key && <> <Button variant="ghost" aria-label={t('pages.Calendar.move_to_another_day', { title: item.title })} onClick={() => move(item.key)}>{t('pages.Calendar.move')}</Button></>}
              </span>
              {moving === item.key && <Move item={item} zone={zone} move={send} close={() => move(undefined)} />}
            </li>)}</ul> : <p>{t('pages.calendar.none')}</p>}
          {current?.data?.moreOnline && <p class="publishing-how">{t('pages.calendar.more_online', { count: current.data.online!.length })}</p>}
          {drags && <p class="publishing-how">{t('pages.Calendar.drag_something_to_another_day')}</p>}
        </section>
      </div>
      <div class="publishing-side">
      {everywhere() && <Releases siteId={siteId} />}
      <section class="publishing-review">
        <h2>{t('pages.calendar.waiting')}</h2>
        {!current ? <Skeleton label={t('pages.calendar.loading')} lines={2} /> : !current.data ?
          <LoadError retry={again}>{t('pages.calendar.noQueue')}</LoadError> :
          current.data.approvals.length ? <ul>{current.data.approvals.map(entry =>
            <li key={entry.id}><a href={href(entry) + '&review=1'}>{entry.title}</a> <small>{entry.kind === 'part' && t('publish.things.part') + ', '}{stateLine(entry.standing)}{entry.dueOn && <>, <b>{t('pages.waiting.by_day', { day: plainDay(entry.dueOn) })}</b></>}</small></li>
          )}</ul> : <p>{t('pages.calendar.noneWaiting')}</p>}
      </section>
      {!!current?.data?.ready?.length && <section class="publishing-review">
        <h2>{t('pages.Calendar.approved')}</h2>
        <ul>{current.data.ready.map(entry =>
          <li key={entry.id}><a href={href(entry) + '&review=1'}>{entry.title}</a> <small>{entry.kind === 'part' && t('publish.things.part') + ', '}{stateLine(entry.standing)}</small></li>
        )}</ul>
      </section>}
      </div>
    </div>
  </Screen>;
}
