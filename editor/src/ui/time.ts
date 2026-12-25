import { LANGUAGE } from '../words/speak';

/** Portuguese ends a short month with a full stop, which reads like the end of the sentence the day is in. */
export const shorter = (day: string): string => (LANGUAGE === 'pt-BR' ? day.replace('.', '') : day);

const recent = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const old = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });

/** A day in few words, like Mar 20. With its year when that is not this one. */
export const shortDay = (at: number | string, now = Date.now()): string => {
  const day = new Date(at);
  return shorter((day.getFullYear() === new Date(now).getFullYear() ? recent : old).format(day));
};

const inUtc = { month: 'short', day: 'numeric', timeZone: 'UTC' } as const;
const utcDay = new Intl.DateTimeFormat(undefined, inUtc);
/** A day that is counted in days since 1970, like Mar 20. */
export const dayOf = (day: number): string => shorter(utcDay.format(day * 864e5));
/** `2027-03-20` as people read it, with the year when it is not this one. */
export const plainDay = (day: string): string =>
  Number.parseInt(day, 10) === new Date().getFullYear() ? dayOf(Date.parse(day) / 864e5) : shorter(new Intl.DateTimeFormat(undefined, { ...inUtc, year: 'numeric' }).format(Date.parse(day)));

/** How every screen writes a moment. The year is there when it is not this one. */
export const momentIn = (timeZone?: string) => {
  const time = { hour: 'numeric', minute: '2-digit', timeZone } as const;
  const [thisYear, other] = [{ month: 'short', day: 'numeric', ...time } as const, { year: 'numeric', month: 'short', day: 'numeric', ...time } as const]
    .map((options) => new Intl.DateTimeFormat(undefined, options));
  return (at: number | Date, now = Date.now()): string =>
    shorter((new Date(at).getFullYear() === new Date(now).getFullYear() ? thisYear : other).format(at));
};

/** A moment, like Mar 20, 9:00 AM. */
export const readable = momentIn();
