const recent = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const old = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });

/** A day in few words, like Mar 20. With its year when that is not this one. */
export const shortDay = (at: number | string, now = Date.now()): string => {
  const day = new Date(at);
  return (day.getFullYear() === new Date(now).getFullYear() ? recent : old).format(day);
};

/** A moment the way every screen shows one, like Mar 20, 2027, 9:00 AM. */
export const readable = (at: number | Date): string =>
  new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
