/** What the calendar says. Change the words here. */
export const calendar = {
  title: 'Calendar',
  hint: (place: string) => `What goes online by itself, and what waits for a review. Days and times are those of the site, ${place}.`,
  today: 'Today',
  before: 'Previous month',
  after: 'Next month',
  day: (date: string, n: number) => (n ? `${date}, ${n} planned` : date),
  loading: 'Loading…',
  failed: 'Couldn’t load the calendar.',
  again: 'Try again',
  none: 'Nothing is planned for this day.',
  waiting: 'Waiting for review',
  noneWaiting: 'Nothing waits for a review.',
  noQueue: 'Couldn’t load this.',
  /** What became of a day that was planned. */
  status: { pending: '', published: 'Went online', stale: 'Changed since, so it did not go online', failed: 'Did not go online' },
};
