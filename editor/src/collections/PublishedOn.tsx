import { useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { FieldControl, type FormContext } from './FieldControl';
import { plannedText } from '../publish/siteZone';
import type { SubField, Value } from './model';
import { PUBLISHED_AT } from './wire';
import { t } from '../words';

const FIELD: SubField = {
  key: PUBLISHED_AT, name: t('publish.date.title'), type: 'datetime', required: false, help: t('publish.date.help'),
};

/** The date that visitors see. It is chosen here only when it is not the day the item first went live. */
export function PublishedOn({ value, first, live, plan, change, form }: {
  value: Value | undefined;
  /** When it first went live, also while it is off the site. */
  first?: number;
  /** Visitors see it now. */
  live: boolean;
  /** The moment it goes online by itself, and the way to choose another one. That will be its date. */
  plan?: { at: string; change?: () => void };
  /** Absent for people who may not publish. */
  change?: (value: Value | undefined) => void;
  form: FormContext;
}) {
  const [open, setOpen] = useState(false);
  const wrong = form.problem(PUBLISHED_AT);
  const planned = value === undefined && first === undefined ? plan : undefined;
  const shown = value ?? planned?.at ?? (first === undefined ? undefined : new Date(first).toISOString().slice(0, 19) + 'Z');
  const ahead = Date.parse(String(shown)) > Date.now();
  const another = planned ? planned.change : change && (() => setOpen(true));
  if (change && (open || wrong)) return <FieldControl field={FIELD} path={PUBLISHED_AT} value={shown} onChange={change} form={form} />;
  if (!change && shown === undefined) return null;
  return (
    <div class="item-field published-on" data-field={PUBLISHED_AT}>
      <span class="field-name">{t('publish.date.title')}</span>
      <span>
        {shown === undefined ? t('publish.date.now') : plannedText(String(shown), ahead)}
        {another && <Button variant="ghost" aria-label={t('publish.date.changeIt')} onClick={another}>{t('publish.date.change')}</Button>}
      </span>
      {ahead && <small class="field-help">{planned || (plan && Date.parse(plan.at) === Date.parse(String(shown))) ? t('publish.date.planned') : t('publish.date.ahead')}</small>}
      {!live && value === undefined && first !== undefined && <small class="field-help">{t('publish.date.kept')}</small>}
    </div>
  );
}
