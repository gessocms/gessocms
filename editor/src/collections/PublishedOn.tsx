import { useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { FieldControl, type FormContext } from './FieldControl';
import { momentText, type SubField, type Value } from './model';
import { PUBLISHED_AT } from './wire';
import { t } from '../words';

const FIELD: SubField = {
  key: PUBLISHED_AT, name: t('collections.PublishedOn.publication_date'), type: 'datetime', required: false,
  help: t('collections.PublishedOn.lists_feeds_and_search_engines'),
};

/** The date that visitors see. It is chosen here only when it is not the day the item first went live. */
export function PublishedOn({ value, first, live, change, form }: {
  value: Value | undefined;
  /** When it first went live, also while it is off the site. */
  first?: number;
  /** Visitors see it now. */
  live: boolean;
  /** Absent for people who may not publish. */
  change?: (value: Value | undefined) => void;
  form: FormContext;
}) {
  const [open, setOpen] = useState(false);
  const wrong = form.problem(PUBLISHED_AT);
  const shown = value ?? (first === undefined ? undefined : new Date(first).toISOString().slice(0, 19) + 'Z');
  if (change && (open || wrong)) return <FieldControl field={FIELD} path={PUBLISHED_AT} value={shown} onChange={change} form={form} />;
  if (!change && shown === undefined) return null;
  return (
    <div class="item-field published-on" data-field={PUBLISHED_AT}>
      <span class="field-name">{t('collections.PublishedOn.publication_date')}</span>
      <span>
        {shown === undefined ? t('collections.PublishedOn.the_moment_you_publish') : momentText(String(shown))}
        {change && <Button variant="ghost" aria-label={t('collections.PublishedOn.change_the_publication_date')} onClick={() => setOpen(true)}>{t('collections.PublishedOn.change')}</Button>}
      </span>
      {!live && value === undefined && first !== undefined && <small class="field-help">{t('collections.PublishedOn.the_day_it_first_went')}</small>}
    </div>
  );
}
