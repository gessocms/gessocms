import { t } from '../words';

/** What was understood of the columns, each with its first value. */
export interface Column { column: string; key: string; name: string; example: string }

export function Columns({ list }: { list: Column[] }) {
  return (
    <details class="loc-more">
      <summary>{t('locations.HeadOffice.columns', { count: list.length })}</summary>
      <ul class="loc-list">{list.map(({ column, name, example }) => <li key={column}><span class="loc-name"><strong>{column}</strong> {name !== column && <small>{t('locations.HeadOffice.column_is', { name })}</small>}</span>{example && <q>{example}</q>}</li>)}</ul>
    </details>
  );
}
