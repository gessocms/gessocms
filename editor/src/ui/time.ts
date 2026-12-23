/** A moment the way every screen shows one, like Mar 20, 2027, 9:00 AM. */
export const readable = (at: number | Date): string =>
  new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** A day in few words, like Mar 20. With its year when that is not this one. */
export const shortDay = (at: number | string, now = Date.now()): string =>
  new Date(at).toLocaleDateString(undefined, {
    month: 'short', day: 'numeric', year: new Date(at).getFullYear() === new Date(now).getFullYear() ? undefined : 'numeric',
  });
