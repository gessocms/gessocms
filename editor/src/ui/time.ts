/** A moment the way every screen shows one, like Mar 20, 2027, 9:00 AM. */
export const readable = (at: number | Date): string =>
  new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
