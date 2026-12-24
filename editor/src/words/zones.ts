/** What people read about the time zone of a site. Change the words here. */
export const zoneWords = {
  title: 'Time zone',
  hint: 'Days and times on your site are the ones on the clock there. Summer time is taken care of. Changing it updates the whole site once.',
  /** `Lisbon time`. */
  place: (city: string) => `${city} time`,
  offer: (here: string) => `Which clock should your site use? Visitors read days and times in UTC now. Your own clock shows ${here}.`,
  use: (here: string) => `Use ${here}`,
  utc: 'Keep UTC',
  busy: 'Updating your site…',
  failed: 'Couldn’t change the time zone.',
  unset: 'UTC, until you choose one',
};
