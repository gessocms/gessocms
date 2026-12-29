/** The clock that visitors read. The editor uses it wherever something is planned. */
import { request } from '../api/request';
import { HERE, toLocal, zoneText } from '../collections/zones';
import { momentIn, shorter } from '../ui/time';
import { t } from '../words';

let chosen: string | null | undefined;
let asked: Promise<void> | undefined;

/** The zone somebody chose. Until then visitors read UTC. That of this device is only for as long as nobody asked. */
export const siteZone = (): string => (chosen === null ? 'UTC' : (chosen ?? HERE));

/** What the server says about a site that was read anyway. */
export function knowZone(zone: string | null | undefined): void {
  if (zone !== undefined) chosen = zone;
}

/** Once, and only where a screen needs it before a site was read. */
export function loadZone(): Promise<void> {
  if (chosen !== undefined) return Promise.resolve();
  return (asked ??= request<{ sites: { timeZone: string | null }[] }>('/sites').then(
    ({ sites }) => knowZone(sites[0]?.timeZone ?? null),
    () => {
      asked = undefined;
    },
  ));
}

/** `Lisbon time`. */
export const zonePlace = (zone: string): string => {
  const at = zone.lastIndexOf('/');
  return at < 0 || zone.startsWith('Etc/') ? zone : t('publish.zones.place', { city: zoneText(zone.slice(at + 1)) });
};

const formats = new Map<string, ReturnType<typeof momentIn>>();
function format(zone: string): ReturnType<typeof momentIn> {
  let found = formats.get(zone);
  // One for the site and one for this device.
  if (!found) formats.set(zone, (found = momentIn(zone)));
  return found;
}

/** A moment on the clock of the site, which is named when `always` or when it is not the one of this device. */
export function plannedText(at: string | number, always = false, zone = siteZone()): string {
  const time = typeof at === 'number' ? at : Date.parse(at);
  if (Number.isNaN(time)) return String(at);
  const differs = zone !== HERE && toLocal(new Date(time).toISOString(), zone) !== toLocal(new Date(time).toISOString(), HERE);
  return format(zone)(time) + (always || differs ? ` ${zonePlace(zone)}` : '');
}

/** Only its day, on the same clock. */
export const plannedDay = (at: string | number, timeZone = siteZone()): string =>
  shorter(new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', timeZone }).format(new Date(at)));
