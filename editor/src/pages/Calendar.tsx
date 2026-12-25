import { useEffect, useState } from 'preact/hooks';
import { toLocal, toUtc } from '../collections/zones';
import { siteZone, zonePlace } from '../publish/siteZone';
import { besideIt, stateLine, tone } from '../publish/standing';
import type { Standing } from '../state/types';
import { Skeleton } from '../ui/kit';
import { LoadError } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { editorHref } from './activity';
import { t } from '../words';

type Entry = { kind: string; id: string; title: string; standing: Standing };
/** What became of a day that was planned. */
const STATUS = { pending: '', published: t('pages.calendar.status.published'), stale: t('pages.calendar.status.stale'), failed: t('pages.calendar.status.failed') };
type Schedule = Entry & { at: number; status: keyof typeof STATUS };
type CalendarData = { schedules: Schedule[]; approvals: Entry[] };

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
const href = ({ kind, id }: Entry) => editorHref(id, kind);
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

  const current = result?.key === key ? result : undefined;
  const byDay = new Map<number, Schedule[]>();
  for (const schedule of current?.data?.schedules ?? []) {
    const day = dayIn(zone, schedule.at);
    byDay.set(day, [...(byDay.get(day) ?? []), schedule]);
  }
  const entries = byDay.get(selected) ?? [];
  const days = Math.round((end - first) / DAY);
  const lead = (new Date(first).getUTCDay() - FIRST + 7) % 7;
  const trailing = (7 - (lead + days) % 7) % 7;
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
            const count = byDay.get(day)?.length ?? 0;
            return <button key={day} type="button" aria-pressed={selected === day}
              aria-current={day === today ? 'date' : undefined}
              aria-label={count ? t('pages.calendar.day', { date: dayLabel.format(day), count }) : dayLabel.format(day)}
              onClick={() => select(day)}>
              <span>{index + 1}</span>
              {(byDay.get(day) ?? []).slice(0, 2).map(item => <small key={item.id + item.at} class={item.status === 'pending' ? 'scheduled' : ''} aria-hidden="true">{item.title}</small>)}
              {count > 2 && <small aria-hidden="true">+{count - 2}</small>}
            </button>;
          })}
          {Array.from({ length: trailing }, (_, index) => <span key={'tail' + index} aria-hidden="true" />)}
        </div>
        <section class="publishing-day">
          <h2>{dayLabel.format(selected)}</h2>
          {!current ? <Skeleton label={t('pages.calendar.loading')} lines={2} /> : !current.data ?
            <LoadError retry={again}>{t('pages.calendar.failed')}</LoadError> :
            entries.length ? <ul>{entries.map(item => <li key={item.id + item.at}>
              <a href={href(item)}>{item.title}</a>{item.kind === 'part' && <small> {t('publish.things.part')}</small>}
              <span><time dateTime={new Date(item.at).toISOString()}>{timeLabel.format(Date.parse(toLocal(new Date(item.at).toISOString(), zone) + 'Z'))}</time>
                {STATUS[item.status] && ` · ${STATUS[item.status]}`}
                {' '}<span class={'state ' + tone(item.standing)}>{stateLine(item.standing)}</span>
                {besideIt(item.standing).map(label => <span class="state beside" key={label}>{label}</span>)}
              </span>
            </li>)}</ul> : <p>{t('pages.calendar.none')}</p>}
        </section>
      </div>
      <section class="publishing-review">
        <h2>{t('pages.calendar.waiting')}</h2>
        {!current ? <Skeleton label={t('pages.calendar.loading')} lines={2} /> : !current.data ?
          <LoadError retry={again}>{t('pages.calendar.noQueue')}</LoadError> :
          current.data.approvals.length ? <ul>{current.data.approvals.map(entry =>
            <li key={entry.id}><a href={href(entry) + '&review=1'}>{entry.title}</a> <small>{entry.kind === 'part' && t('publish.things.part') + ', '}{stateLine(entry.standing)}</small></li>
          )}</ul> : <p>{t('pages.calendar.noneWaiting')}</p>}
      </section>
    </div>
  </Screen>;
}
