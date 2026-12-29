/** The zones that somebody can choose. Only fields with a zone need them. */
import { stored, store as keep } from './remember';
import { ahead, HERE, zoneText } from './zones';

const KEY = 'gesso:zone';
const isZone = (zone: string) => {
  try {
    ahead(zone, 0);
    return true;
  } catch {
    return false;
  }
};
/** The one somebody chose last in a date field, or else the one of the site. */
export function usualZone(site: string): string {
  const zone = stored(KEY);
  return typeof zone === 'string' && isZone(zone) ? zone : site;
}
export const rememberZone = (zone: string) => keep(KEY, zone);

/** Every zone, with the one of this device and UTC first. */
export function zones(current: string): string[] {
  const all = Intl.supportedValuesOf?.('timeZone') ?? [];
  return [...new Set([HERE, 'UTC', current, ...all])];
}

/** `Europe/Berlin (GMT+1)`. */
export function zoneName(zone: string, at = Date.now()): string {
  const minutes = Math.round(ahead(zone, at) / 60_000);
  const [hours, rest] = [Math.floor(Math.abs(minutes) / 60), Math.abs(minutes) % 60];
  const offset = minutes ? `GMT${minutes < 0 ? '-' : '+'}${hours}${rest ? ':' + String(rest).padStart(2, '0') : ''}` : 'GMT';
  return `${zoneText(zone)} (${offset})`;
}
