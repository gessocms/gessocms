import { useEffect, useState } from 'preact/hooks';
import { toLocal, toUtc } from '../collections/zones';
import { siteZone, zonePlace } from '../publish/siteZone';
import { besideIt, stateLine, tone } from '../publish/standing';
import type { Standing } from '../state/types';
import { calendar as words } from '../words/calendar';

type Entry = { kind: 'page' | 'item'; id: string; title: string; standing: Standing };
type Schedule = Entry & { at: number; status: keyof typeof words.status };
type CalendarData = { schedules: Schedule[]; approvals: Entry[] };

// Days are those of the site. They are counted in UTC here, where every day has 24 hours.
const text = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(undefined, { timeZone: 'UTC', ...options });
const monthLabel = text({ month: 'long', year: 'numeric' });
const dayLabel = text({ dateStyle: 'full' });
const timeLabel = text({ timeStyle: 'short' });
const weekdayLabel = text({ weekday: 'short' });
const weekdays = Array.from({ length: 7 }, (_, index) => weekdayLabel.format(Date.UTC(2024, 0, 7 + index)));
const href = ({ kind, id }: Entry) => `?${kind}=` + encodeURIComponent(id);
const DAY = 86_400_000;
const nameOf = (day: number) => new Date(day).toISOString().slice(0, 10);

/** The day in `zone`, as its midnight in UTC. */
export const dayIn = (zone: string, at: number): number => Date.parse(toLocal(new Date(at).toISOString(), zone).slice(0, 10) + 'T00:00Z');
/** The moment that this day begins in `zone`. */
export const startIn = (zone: string, day: number): number => Date.parse(toUtc(nameOf(day) + 'T00:00', zone));

export function Calendar({ siteId }: { siteId: string }) {
  const zone = siteZone();
  const today = dayIn(zone, Date.now());
  const [selected, select] = useState(today);
  const [result, setResult] = useState<{ key: string; data?: CalendarData }>();
  const [retry, setRetry] = useState(0);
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

  const current = result?.key === key ? result : undefined;
  const byDay = new Map<number, Schedule[]>();
  for (const schedule of current?.data?.schedules ?? []) {
    const day = dayIn(zone, schedule.at);
    byDay.set(day, [...(byDay.get(day) ?? []), schedule]);
  }
  const entries = byDay.get(selected) ?? [];
  const days = Math.round((end - first) / DAY);
  const lead = new Date(first).getUTCDay();
  const trailing = (7 - (lead + days) % 7) % 7;
  return <section class="publishing-calendar" aria-labelledby="publishing-title">
    <header class="publishing-calendar-heading">
      <h1 id="publishing-title">{words.title}</h1>
      <p>{words.hint(zonePlace(zone))}</p>
    </header>
    <div class="publishing-calendar-layout">
      <div class="publishing-month">
        <div class="publishing-month-controls">
          <h2 aria-live="polite">{monthLabel.format(first)}</h2>
          <div>
            <button class="quiet" type="button" onClick={() => select(today)}>{words.today}</button>
            <button class="quiet" type="button" aria-label={words.before} onClick={() => select(Date.UTC(year, month - 1, 1))}>‹</button>
            <button class="quiet" type="button" aria-label={words.after} onClick={() => select(end)}>›</button>
          </div>
        </div>
        <div class="publishing-grid">
          {weekdays.map((day, index) => <span key={index} class="publishing-weekday">{day}</span>)}
          {Array.from({ length: lead }, (_, index) => <span key={'empty' + index} aria-hidden="true" />)}
          {Array.from({ length: days }, (_, index) => {
            const day = first + index * DAY;
            const count = byDay.get(day)?.length ?? 0;
            return <button key={day} type="button" aria-pressed={selected === day}
              aria-current={day === today ? 'date' : undefined}
              aria-label={words.day(dayLabel.format(day), count)}
              onClick={() => select(day)}>
              <span>{index + 1}</span>
              {count > 0 && <small aria-hidden="true">{count}</small>}
            </button>;
          })}
          {Array.from({ length: trailing }, (_, index) => <span key={'tail' + index} aria-hidden="true" />)}
        </div>
        <section class="publishing-day">
          <h2>{dayLabel.format(selected)}</h2>
          {!current ? <p role="status">{words.loading}</p> : !current.data ?
            <p role="alert">{words.failed} <button type="button" class="quiet" onClick={() => { setResult(undefined); setRetry(value => value + 1); }}>{words.again}</button></p> :
            entries.length ? <ul>{entries.map(item => <li key={item.id + item.at}>
              <a href={href(item)}>{item.title}</a>
              <span><time dateTime={new Date(item.at).toISOString()}>{timeLabel.format(Date.parse(toLocal(new Date(item.at).toISOString(), zone) + 'Z'))}</time>
                {words.status[item.status] && ` · ${words.status[item.status]}`}
                {' '}<span class={'state ' + tone(item.standing)}>{stateLine(item.standing)}</span>
                {besideIt(item.standing).map(label => <span class="state beside" key={label}>{label}</span>)}
              </span>
            </li>)}</ul> : <p>{words.none}</p>}
        </section>
      </div>
      <section class="publishing-review">
        <h2>{words.waiting}</h2>
        {!current ? <p role="status">{words.loading}</p> : !current.data ? <p>{words.noQueue}</p> :
          current.data.approvals.length ? <ul>{current.data.approvals.map(entry =>
            <li key={entry.id}><a href={href(entry) + '&review=1'}>{entry.title}</a> <small>{stateLine(entry.standing)}</small></li>
          )}</ul> : <p>{words.noneWaiting}</p>}
      </section>
    </div>
  </section>;
}
