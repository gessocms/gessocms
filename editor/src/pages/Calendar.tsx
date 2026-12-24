import { useEffect, useState } from 'preact/hooks';
import { t } from '../words';

const statuses = { pending: t('pages.Calendar.scheduled'), published: t('pages.Calendar.published'), stale: t('pages.Calendar.draft_changed'), failed: t('pages.Calendar.failed') };
type Entry = { kind: 'page' | 'item'; id: string; title: string };
type Schedule = Entry & { at: number; status: keyof typeof statuses };
type CalendarData = { schedules: Schedule[]; approvals: Entry[] };

const monthLabel = new Intl.DateTimeFormat(undefined, { month: 'long', year: 'numeric' });
const dayLabel = new Intl.DateTimeFormat(undefined, { dateStyle: 'full' });
const timeLabel = new Intl.DateTimeFormat(undefined, { timeStyle: 'short' });
const weekdayLabel = new Intl.DateTimeFormat(undefined, { weekday: 'short' });
const weekdays = Array.from({ length: 7 }, (_, index) => weekdayLabel.format(new Date(2024, 0, 7 + index)));
const href = ({ kind, id }: Entry) => `?${kind}=` + encodeURIComponent(id);

export function Calendar({ siteId }: { siteId: string }) {
  const [selected, select] = useState(() => new Date());
  const [result, setResult] = useState<{ key: string; data?: CalendarData }>();
  const [retry, setRetry] = useState(0);
  const year = selected.getFullYear();
  const month = selected.getMonth();
  const first = new Date(year, month, 1);
  const end = new Date(year, month + 1, 1);
  const params = new URLSearchParams({ site: siteId, start: String(+first), end: String(+end) });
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
  const schedulesByDay = new Map<number, Schedule[]>();
  for (const schedule of current?.data?.schedules ?? []) {
    const day = new Date(schedule.at).getDate();
    const entries = schedulesByDay.get(day) ?? [];
    entries.push(schedule);
    schedulesByDay.set(day, entries);
  }
  const daySchedules = schedulesByDay.get(selected.getDate()) ?? [];
  const today = new Date();
  const days = new Date(year, month + 1, 0).getDate();
  const trailing = (7 - (first.getDay() + days) % 7) % 7;
  return <section class="publishing-calendar" aria-labelledby="publishing-title">
    <header class="publishing-calendar-heading">
      <h1 id="publishing-title">{t('pages.Calendar.publishing_calendar')}</h1>
      <p>{t('pages.Calendar.scheduled_publishes_and_pages_and')}</p>
    </header>
    <div class="publishing-calendar-layout">
      <div class="publishing-month">
        <div class="publishing-month-controls">
          <h2 aria-live="polite">{monthLabel.format(first)}</h2>
          <div>
            <button class="quiet" type="button" onClick={() => select(new Date())}>{t('pages.Calendar.today')}</button>
            <button class="quiet" type="button" aria-label={t('pages.Calendar.previous_month')} onClick={() => select(new Date(year, month - 1, 1))}>‹</button>
            <button class="quiet" type="button" aria-label={t('pages.Calendar.next_month')} onClick={() => select(new Date(year, month + 1, 1))}>›</button>
          </div>
        </div>
        <div class="publishing-grid">
          {weekdays.map((day, index) => <span key={index} class="publishing-weekday">{day}</span>)}
          {Array.from({ length: first.getDay() }, (_, index) => <span key={'empty' + index} aria-hidden="true" />)}
          {Array.from({ length: days }, (_, index) => {
            const day = index + 1;
            const date = new Date(year, month, day);
            const count = schedulesByDay.get(day)?.length ?? 0;
            const isToday = date.toDateString() === today.toDateString();
            return <button key={day} type="button" aria-pressed={selected.getDate() === day}
              aria-current={isToday ? 'date' : undefined}
              aria-label={dayLabel.format(date) + (count ? t('pages.Calendar.scheduled_entries') + count : '')}
              onClick={() => select(date)}>
              <span>{day}</span>
              {count > 0 && <small aria-hidden="true">{count}</small>}
            </button>;
          })}
          {Array.from({ length: trailing }, (_, index) => <span key={'tail' + index} aria-hidden="true" />)}
        </div>
        <section class="publishing-day">
          <h2>{dayLabel.format(selected)}</h2>
          {!current ? <p role="status">{t('pages.Calendar.loading_schedule')}</p> : !current.data ?
            <p role="alert">{t('pages.Calendar.couldnt_load_the_calendar')} <button type="button" class="quiet" onClick={() => { setResult(undefined); setRetry(value => value + 1); }}>{t('pages.Calendar.retry')}</button></p> :
            daySchedules.length ? <ul>{daySchedules.map(item => <li key={item.id}>
              <a href={href(item)}>{item.title}</a>
              <span><time dateTime={new Date(item.at).toISOString()}>{timeLabel.format(item.at)}</time> · {statuses[item.status]}</span>
            </li>)}</ul> : <p>{t('pages.Calendar.no_publishing_entries_for_this')}</p>}
        </section>
      </div>
      <section class="publishing-review">
        <h2>{t('pages.Calendar.awaiting_review')}</h2>
        {!current ? <p role="status">{t('pages.Calendar.loading_queue')}</p> : !current.data ? <p>{t('pages.Calendar.review_queue_unavailable')}</p> :
          current.data.approvals.length ? <ul>{current.data.approvals.map(entry =>
            <li key={entry.id}><a href={href(entry) + '&review=1'}>{entry.title}</a></li>
          )}</ul> : <p>{t('pages.Calendar.nothing_awaits_review')}</p>}
      </section>
    </div>
  </section>;
}
