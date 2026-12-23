import { useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { FieldControl, type FormContext } from './FieldControl';
import { momentText, type SubField, type Value } from './model';
import { PUBLISHED_AT } from './wire';

const FIELD: SubField = {
  key: PUBLISHED_AT, name: 'Publication date', type: 'datetime', required: false,
  help: 'Lists, feeds and search engines use this date. Visitors see it once you publish.',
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
      <span class="field-name">Publication date</span>
      <span>
        {shown === undefined ? 'The moment you publish' : momentText(String(shown))}
        {change && <Button variant="ghost" aria-label="Change the publication date" onClick={() => setOpen(true)}>Change</Button>}
      </span>
      {!live && value === undefined && first !== undefined && <small class="field-help">The day it first went live. It keeps it when you publish it again.</small>}
    </div>
  );
}
