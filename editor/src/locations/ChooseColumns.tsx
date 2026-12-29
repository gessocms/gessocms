import { Select } from '../ui/controls';
import { t } from '../words';

/** A column of the file with its first value, and what it was taken for: a key, or nothing. */
export interface Read { column: string; key: string | null; name: string | null; example: string }
/** What a column can be. Days and the web address are no fields of the site, so they have no name from the server. */
export interface Choice { key: string; name: string | null }

const DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'];
const day = new Intl.DateTimeFormat(undefined, { weekday: 'long', timeZone: 'UTC' });

/** What people call it. The first of January 2024 was a Monday. */
export const nameOf = ({ key, name }: Choice): string =>
  name ?? (DAYS.includes(key) ? day.format(Date.UTC(2024, 0, 1 + DAYS.indexOf(key))) : key === 'web_address' ? t('locations.HeadOffice.web_address') : key);

export function ChooseColumns({ list, choices, choose }: { list: Read[]; choices: Choice[]; choose: (column: string, key: string) => void }) {
  const known = list.filter(({ key }) => key).length;
  return (
    <details class="loc-more" open={known < list.length}>
      <summary>{t('locations.HeadOffice.columns', { count: known })}</summary>
      <ul class="loc-list">{list.map(({ column, key, example }, at) => (
        <li key={`${at} ${column}`}>
          <span class="loc-name"><strong>{column}</strong>{example && <q>{example}</q>}</span>
          <Select aria-label={t('locations.HeadOffice.column_what', { column })} value={key ?? ''} onChange={(event) => choose(column, event.currentTarget.value)}>
            <option value="">{t('locations.HeadOffice.column_out')}</option>
            {choices.map((one) => <option key={one.key} value={one.key}>{nameOf(one)}</option>)}
          </Select>
        </li>
      ))}</ul>
    </details>
  );
}
