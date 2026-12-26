import { useState } from 'preact/hooks';
import { TextArea } from '../collections/FieldControl';
import { loadMediaPicker } from '../media/load';
import { Button, Input, Select } from '../ui/controls';
import { announce } from '../ui/notice';
import { Field } from '../ui/kit';
import { t } from '../words';
import type { Kind, Section } from './model';

export const KINDS: Record<Kind, string> = {
  text: t('locations.SectionForm.text'),
  both: t('locations.SectionForm.both'),
  picture: t('locations.SectionForm.picture'),
  notice: t('locations.SectionForm.notice'),
  button: t('locations.SectionForm.button'),
};

/** One picture of the library, with a word about what it shows. */
export function Picture({ src, alt, disabled, change }: { src?: string; alt?: string; disabled?: boolean; change: (next: { src: string; alt: string }) => void }) {
  const [Picker, open] = useState<Awaited<ReturnType<typeof loadMediaPicker>>['MediaPicker']>();
  const choose = () => void loadMediaPicker().then((mod) => open(() => mod.MediaPicker), () => announce(t('locations.SectionForm.no_library')));
  return (
    <div class="loc-picture">
      {src && <img src={src} alt="" loading="lazy" />}
      <div class="loc-row">
        <Button disabled={disabled} onClick={choose}>{src ? t('locations.SectionForm.other_picture') : t('locations.SectionForm.choose_picture')}</Button>
        {src && <Button variant="ghost" disabled={disabled} onClick={() => change({ src: '', alt: '' })}>{t('locations.SectionForm.no_picture')}</Button>}
      </div>
      {src && (
        <Field label={t('locations.SectionForm.alt')} help={t('locations.SectionForm.alt_help')}>
          {(props) => <Input {...props} maxLength={300} disabled={disabled} value={alt ?? ''} onInput={(event) => change({ src, alt: event.currentTarget.value })} />}
        </Field>
      )}
      {Picker && <Picker onClose={() => open(undefined)} onPick={(picked, item) => {
        change({ src: picked.src, alt: item.alt ?? '' });
        open(undefined);
      }} />}
    </div>
  );
}

/** The words and the picture of a section. How it looks is the design of the site. */
export function SectionForm({ section, change, disabled }: { section: Section; change: (next: Section) => void; disabled?: boolean }) {
  const set = (next: Partial<Section>) => change({ ...section, ...next });
  const { kind } = section;
  const line = (key: 'title' | 'label' | 'href', label: string, placeholder?: string) => (
    <Field label={label}>
      {(props) => <Input {...props} maxLength={300} disabled={disabled} placeholder={placeholder} value={section[key] ?? ''} onInput={(event) => set({ [key]: event.currentTarget.value })} />}
    </Field>
  );
  return (
    <div class="loc-section">
      <Field label={t('locations.SectionForm.kind')}>
        {(props) => (
          <Select {...props} disabled={disabled} value={kind} onChange={(event) => set({ kind: event.currentTarget.value as Kind })}>
            {Object.entries(KINDS).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          </Select>
        )}
      </Field>
      {kind !== 'picture' && kind !== 'button' && line('title', t('locations.SectionForm.title'))}
      {kind !== 'picture' && kind !== 'button' && (
        <Field label={t('locations.SectionForm.words')}>
          {({ id }) => <TextArea id={id} rows={3} disabled={!!disabled} value={section.text ?? ''} change={(text) => set({ text: typeof text === 'string' ? text : '' })} />}
        </Field>
      )}
      {(kind === 'picture' || kind === 'both') && <Picture src={section.src} alt={section.alt} disabled={disabled} change={set} />}
      {kind !== 'picture' && line('label', kind === 'button' ? t('locations.SectionForm.label') : t('locations.SectionForm.label_if'))}
      {(kind === 'button' || section.label) && line('href', t('locations.SectionForm.href'), 'https://')}
    </div>
  );
}
