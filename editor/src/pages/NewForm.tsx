import { useState } from 'preact/hooks';
import { Button, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { KIND_OPTIONS, type Field, type Kind } from './formFields';
import { fieldPayload, MAX_FIELDS, parseOptions } from './formsLogic';
import { t } from '../words';

interface DraftField extends Field { key: number; optionsText: string }
const blankField = (key: number): DraftField => ({ key, label: '', kind: 'text', required: true, optionsText: '' });
const BLANK = { title: '', fields: [blankField(0)] };

/** Name and fields of a new form. */
export function NewForm({ create, close }: {
  create: (form: { title: string; fields: Field[] }) => Promise<void>;
  close: () => void;
}) {
  const [draft, setDraft] = useState(BLANK);
  const [nextKey, setNextKey] = useState(1);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(differs(draft, BLANK));
  const { title, fields } = draft;
  const change = (next: Partial<typeof draft>) => {
    errors.clear();
    setDraft(old => ({ ...old, ...next }));
  };
  const updateField = (key: number, next: Partial<DraftField>) =>
    change({ fields: fields.map(field => field.key === key ? { ...field, ...next } : field) });

  async function submit(event: Event) {
    event.preventDefault();
    setBusy(true);
    errors.clear();
    try {
      await create({
        title,
        fields: fields.map(field => fieldPayload({
          label: field.label, kind: field.kind, required: field.required, options: parseOptions(field.optionsText),
        })),
      });
    } catch (cause) {
      errors.fail(cause);
    }
    setBusy(false);
  }

  return <form class="site-forms-panel" onSubmit={submit}>
    <h2>{t('pages.NewForm.new_form')}</h2>
    <label>{t('pages.NewForm.form_name')} <Input value={title} required maxLength={100} onInput={event => change({ title: event.currentTarget.value })} {...errors.at('title')} />
      {errors.note('title')}
    </label>
    <div class="site-forms-fields">
      {fields.map((field, index) => <fieldset class="site-forms-field" key={field.key}>
        <legend>{t('pages.NewForm.field', { value: index + 1 })}</legend>
        <label>{t('pages.NewForm.label')} <Input value={field.label} required maxLength={80} onInput={event => updateField(field.key, { label: event.currentTarget.value })}
          {...errors.at(`fields.${index}.label`)} />
          {errors.note(`fields.${index}.label`)}
        </label>
        <label>{t('pages.NewForm.type')} <Select value={field.kind} onChange={event => updateField(field.key, { kind: event.currentTarget.value as Kind })}>
          {KIND_OPTIONS.map(option => <option key={option.value} value={option.value}>{option.label}</option>)}
        </Select></label>
        {field.kind === 'select' && <label class="site-forms-options">{t('pages.NewForm.options')} <textarea class="g-input" rows={3} required maxLength={2400} value={field.optionsText}
          onInput={event => updateField(field.key, { optionsText: event.currentTarget.value })} placeholder={t('pages.NewForm.one_option_per_line')}
          {...errors.at(`fields.${index}.options`)} />
          {errors.note(`fields.${index}.options`)}
        </label>}
        <label class="site-forms-checkbox"><input type="checkbox" checked={field.required} onChange={event => updateField(field.key, { required: event.currentTarget.checked })} /> {t('pages.NewForm.required')}</label>
        <Button disabled={fields.length === 1} aria-label={t('pages.NewForm.remove_field', { value: index + 1 })}
          onClick={() => change({ fields: fields.filter(item => item.key !== field.key) })}>{t('pages.NewForm.remove')}</Button>
      </fieldset>)}
    </div>
    <div class="site-forms-actions">
      <Button disabled={fields.length >= MAX_FIELDS} onClick={() => {
        change({ fields: [...fields, blankField(nextKey)] });
        setNextKey(nextKey + 1);
      }}>{t('pages.NewForm.add_field')}</Button>
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>{t('pages.NewForm.cancel')}</Button>
      <Button disabled={busy} variant="primary" type="submit">{t('pages.NewForm.create_form')}</Button>
      {errors.rest()}
    </div>
  </form>;
}
