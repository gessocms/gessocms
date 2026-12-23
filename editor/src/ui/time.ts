const recent = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const old = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
/** A day, with its year when that is another one. */
export const dateText = (at: number, now = Date.now()): string =>
  (new Date(at).getFullYear() === new Date(now).getFullYear() ? recent : old).format(at);

/** A moment the way every screen shows one, like Mar 20, 2027, 9:00 AM. */
export const readable = (at: number | Date): string =>
  new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
