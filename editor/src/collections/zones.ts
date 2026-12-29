/** Moments in a time zone. The server keeps them as `2026-12-22T09:30:00Z`. */

const formats = new Map<string, Intl.DateTimeFormat>();
function format(zone: string): Intl.DateTimeFormat {
  let found = formats.get(zone);
  if (!found) {
    found = new Intl.DateTimeFormat('en-US', {
      timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric',
    });
    formats.set(zone, found);
  }
  return found;
}

/** How far the clocks of the zone are ahead of UTC at a moment. */
export function ahead(zone: string, at: number): number {
  const part = Object.fromEntries(format(zone).formatToParts(at).map((p) => [p.type, Number(p.value)]));
  return Date.UTC(part.year, part.month - 1, part.day, part.hour, part.minute, part.second) - Math.floor(at / 1000) * 1000;
}

/** What the clocks show, for a date and time control. */
export function toLocal(utc: string, zone: string): string {
  const at = Date.parse(utc);
  return Number.isNaN(at) ? '' : new Date(at + ahead(zone, at)).toISOString().slice(0, 16);
}

/**
 * The moment when the clocks show this. An hour that is skipped in spring means
 * the one after it, and one that comes twice in autumn means the first.
 */
export function toUtc(local: string, zone: string): string {
  const wall = Date.parse(local + 'Z');
  if (Number.isNaN(wall)) return '';
  const day = 86_400_000;
  // The zone's clocks change at most once within two days.
  const [before, after] = [wall - ahead(zone, wall - day), wall - ahead(zone, wall + day)];
  const at = [before, after].sort((a, b) => a - b).find((time) => time + ahead(zone, time) === wall) ?? before;
  return new Date(at).toISOString().slice(0, 19) + 'Z';
}

export const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';

/** The names of zones have no accents. People write these cities with them. Without their first letter. */
const ACCENTS = 'raguaína,sunción,elém,ogotá,ancún,órdoba,uiabá,uraçao,irunepé,aceió,azatlán,érida,ouméa,antarém,ão,ucumán'.split(',');
const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '');
/** `São Paulo` or, of a whole zone, `America/São Paulo`. */
export const zoneText = (zone: string): string =>
  zone.replace(/_/g, ' ').replace(/([A-Z])([a-z]+)/g, (_, first, rest) => first + (ACCENTS.find((one) => plain(one) === rest) ?? rest));
