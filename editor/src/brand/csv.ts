import { t } from '../words';
import type { Location } from './api';

/** Rows of a table from a file, with commas, semicolons or tabs between the cells. */
export function readTable(text: string): string[][] {
  text = text.replace(/^\uFEFF/, '');
  const first = text.slice(0, text.search(/[\r\n]|$/));
  const between = [',', ';', '\t'].map((sign) => [first.split(sign).length, sign] as const).sort(([a], [b]) => b - a)[0][1];
  const rows: string[][] = [];
  let [row, cell, quoted] = [[] as string[], '', false];
  for (let at = 0; at < text.length; at++) {
    const sign = text[at];
    if (quoted) {
      if (sign !== '"') cell += sign;
      else if (text[at + 1] === '"') cell += text[++at];
      else quoted = false;
    } else if (sign === '"' && !cell) quoted = true;
    else if (sign === between) { row.push(cell); cell = ''; }
    else if (sign === '\n' || sign === '\r') {
      if (sign === '\r' && text[at + 1] === '\n') at++;
      rows.push([...row, cell]);
      [row, cell] = [[], ''];
    } else cell += sign;
  }
  if (cell || row.length) rows.push([...row, cell]);
  return rows.filter((cells) => cells.some((one) => one.trim()));
}

/** A cell that a spreadsheet would take for a formula stays text. */
const safe = (cell: string) => (/^[=+\-@\t\r]/.test(cell) && !/^[+-]?[\d\s().-]+$/.test(cell) ? "'" + cell : cell);
const quote = (cell: string) => (/[",;\r\n]/.test(cell) ? `"${cell.replaceAll('"', '""')}"` : cell);

export const writeTable = (rows: string[][]) => rows.map((row) => row.map((cell) => quote(safe(cell))).join(',') + '\r\n').join('');

export const tableOf = (locations: Location[], keys: string[]) =>
  writeTable([['name', 'groups', 'zone', ...keys], ...locations.map((one) => [one.name, one.groups.join('; '), one.zone ?? '', ...keys.map((key) => one.values[key] ?? '')])]);

export interface Row { name: string; groups?: string[]; zone?: string; values: Record<string, string> }

/** What a table says about locations. `strange` are the columns that head office has no value for. */
export function locationsIn(rows: string[][], keys: string[]): { rows: Row[]; strange: string[]; read: { column: string; key: string; name: string; example: string }[] } | undefined {
  const heads = rows[0]?.map((head) => head.trim().toLowerCase()) ?? [];
  const name = heads.indexOf('name');
  if (name < 0) return undefined;
  const groups = heads.findIndex((head) => head === 'groups' || head === 'group');
  const zone = heads.findIndex((head) => head === 'zone' || head === 'time zone' || head === 'timezone');
  const known = keys.flatMap((key) => (heads.includes(key) ? [[key, heads.indexOf(key)] as const] : []));
  const first = rows.slice(1).find((row) => row[name]?.trim()) ?? [];
  const says = (at: number, key: string, name: string) => (at < 0 ? [] : [{ column: rows[0][at].trim(), key, name, example: (first[at] ?? '').trim() }]);
  return {
    read: [...says(name, 'name', t('brand.Table.name')), ...says(groups, 'groups', t('locations.HeadOffice.groups')), ...says(zone, 'zone', t('brand.Table.zone')), ...known.flatMap(([key, at]) => says(at, key, `{${key}}`))],
    strange: heads.filter((head, at) => head && at !== name && at !== groups && at !== zone && !keys.includes(head)),
    rows: rows.slice(1).filter((row) => row[name]?.trim()).map((row) => ({
      name: row[name].trim(),
      groups: groups < 0 ? undefined : (row[groups] ?? '').split(/[;|]/).map((group) => group.trim()).filter(Boolean),
      ...(zone >= 0 && row[zone]?.trim() && { zone: row[zone].trim() }),
      // An apostrophe that keeps a cell from being a formula is not part of it.
      values: Object.fromEntries(known.map(([key, at]) => [key, (row[at] ?? '').trim().replace(/^'(?=[=+\-@])/, '')])),
    })),
  };
}
