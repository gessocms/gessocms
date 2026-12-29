import { useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import type { Tongue } from '../pages/liveApi';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Badge, Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { useUnsaved } from '../ui/unsaved';
import { readForms, saveWords, type Form, type Words } from './api';
import { t } from '../words';

/** What the forms of the site say in one of the other languages. */
export function FormWords({ siteId, tongue, main }: { siteId: string; tongue: Tongue; main: Tongue }) {
  const { value: forms, error, reload } = useLoaded((signal) => readForms(siteId, signal), [siteId]);
  if (error) return <LoadError retry={reload}>{t('languages.Languages.failed')}</LoadError>;
  if (!forms) return <Skeleton rows label={t('languages.Languages.loading')} />;
  if (!forms.length) return <p>{t('languages.Languages.nothing')}</p>;
  return (
    <>
      <p class="lang-hint">{t('languages.FormWords.how', { name: main.name })}</p>
      {forms.map((form) => <One key={form.id + JSON.stringify(form.words?.[tongue.lang])} {...{ siteId, tongue, form }} saved={reload} />)}
    </>
  );
}

function One({ siteId, tongue, form, saved }: { siteId: string; tongue: Tongue; form: Form; saved: () => void }) {
  const stored = form.words?.[tongue.lang];
  const start: Words = {
    title: stored?.title ?? '',
    fields: form.fields.map(({ options }, at) => ({
      label: stored?.fields[at]?.label ?? '',
      ...(options?.length && { options: options.map((_, nr) => stored?.fields[at]?.options?.[nr] ?? '') }),
    })),
  };
  const [words, set] = useState(start);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const dirty = JSON.stringify(words) !== JSON.stringify(start);
  useUnsaved(dirty);
  const change = (next: Words) => {
    errors.clear();
    set(next);
  };
  const setField = (at: number, part: Partial<Words['fields'][number]>) => change({ ...words, fields: words.fields.map((field, i) => (i === at ? { ...field, ...part } : field)) });
  async function save(event: Event) {
    event.preventDefault();
    wait(true);
    errors.clear();
    try {
      const done = await withApproval('publish', { siteId, kind: 'form.words', targetId: form.id, change: { lang: tongue.lang, words: { title: words.title, fields: words.fields } }, sent: () => set(start) }, (headers) => saveWords(siteId, form.id, tongue.lang, words, headers));
      if (done) {
        announce(t('languages.FormWords.saved'));
        saved();
      }
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  }
  const side = { lang: tongue.lang, dir: tongue.rtl ? 'rtl' : 'ltr' } as const;
  const text = (key: string, field: string, original: string, value: string, input: (text: string) => void, most: number) => (
    <label key={key}>
      <span>{original} {stored?.old?.includes(key) && value && <Badge tone="warn">{t('languages.Translate.original_changed')}</Badge>}</span>
      <Input {...side} dir={value ? side.dir : undefined} maxLength={most} value={value} placeholder={original} onInput={(e) => input(e.currentTarget.value)} {...errors.at(field)} />
      {errors.note(field)}
    </label>
  );
  const there = words.title || words.fields.some(({ label }) => label);
  return (
    <details class="lang-words" open={dirty || undefined}>
      <summary><strong>{form.title}</strong> <Badge tone={there ? 'good' : 'plain'}>{there ? t('languages.state.done') : t('languages.state.none')}</Badge></summary>
      <form class="lang-form" onSubmit={save}>
        <fieldset disabled={busy}>
          {text('title', 'title', form.title, words.title, (title) => change({ ...words, title }), 100)}
          {form.fields.map((field, at) => (
            <div key={at} class="lang-field">
              {text(`${at}.label`, `fields.${at}.label`, field.label, words.fields[at]!.label, (label) => setField(at, { label }), 80)}
              {!!field.options?.length && <div class="lang-options">
                {field.options.map((option, nr) => text(`${at}.${nr}`, nr ? '' : `fields.${at}.options`, option, words.fields[at]!.options![nr]!, (own) => setField(at, { options: words.fields[at]!.options!.map((one, i) => (i === nr ? own : one)) }), 80))}
              </div>}
            </div>
          ))}
        </fieldset>
        <div class="settings-actions">
          <Button variant="primary" type="submit" disabled={busy || !dirty}>{busy ? t('pages.Site.saving') : can('publish') ? t('languages.MenuWords.save') : t('pages.ApprovalDialog.send_for_review')}</Button>
          {errors.rest()}
        </div>
      </form>
    </details>
  );
}
