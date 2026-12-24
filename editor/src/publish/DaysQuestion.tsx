import { RequestError } from '../api/request';
import { Button } from '../ui/controls';
import { zonePlace } from './siteZone';
import { t } from '../words';

export type MidnightDates = 'days' | 'moments';

/** Imported dates of which nobody knows whether the source named a time. */
export interface Unclear {
  zone: string;
  count: number;
  title: string;
  at: number;
}

/** What the server asks before it changes the time zone, if that is why it refused. */
export function unclearIn(cause: unknown, zone: string): Unclear | undefined {
  if (!(cause instanceof RequestError) || cause.code !== 'dates_unclear') return;
  const { count, title, at } = cause.body;
  return { zone, count: Number(count), title: String(title), at: Date.parse(String(at)) };
}

const day = (at: number, zone: string) => new Intl.DateTimeFormat(undefined, { dateStyle: 'long', timeZone: zone }).format(at);

export function DaysQuestion({ about, busy, answer }: { about: Unclear; busy: boolean; answer: (is: MidnightDates) => void }) {
  const { zone, count, title, at } = about;
  const now = day(at, 'UTC');
  return (
    <>
      <p role="status">{t('publish.zones.days', { count, title, now, place: zonePlace(zone), then: day(at, zone) })}</p>
      <div>
        <Button variant="primary" disabled={busy} onClick={() => answer('days')}>{busy ? t('publish.zones.busy') : t('publish.zones.keepDays')}</Button>
        <Button disabled={busy} onClick={() => answer('moments')}>{t('publish.zones.keepTimes')}</Button>
      </div>
    </>
  );
}
