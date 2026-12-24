import { useId, useState } from 'preact/hooks';
import { blockName } from '../blocks/registry';
import { hrefError, wordsOf } from '../panels/design/content';
import { host } from '../panels/design/host';
import { loadMediaPicker } from '../media/load';
import { RichTextField } from '../richtext/Lazy';
import type { OwnWords } from '../state/types';
import { toSections, type PartNode } from './ops';
import { ownFields, withOwn, type OwnField } from './own';
import './parts.css';

const LABELS = { text: 'Words', href: 'Link', src: 'Picture', alt: 'Describe the picture' };
const escaped = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** What a page says itself in a shared part, and the way out of it. */
export function PartFields({ node, canEdit }: { node: PartNode; canEdit: boolean }) {
  const { store, useDoc } = host();
  const root = useDoc((s) => s.page?.root);
  const part = useDoc((s) => s.parts?.[node.props.part]);
  const loaded = useDoc((s) => !!s.parts);
  if (!part) {
    return <p class="d-note" role="status">{loaded ? 'This shared part does not exist any more. Remove this block.' : 'Loading the shared part…'}</p>;
  }
  const own = node.props.own ?? {};
  const fields = ownFields(part.blocks ?? []);
  const save = (value: OwnWords) => store.apply([{ op: 'set', id: node.id, prop: 'own', value }]);
  return (
    <details class="d-sec part-fields" open>
      <summary>Shared part</summary>
      <p class="d-note">
        “{part.name}” is the same on every page that uses it. What you write here is only for this page.
        {part.publishedAt === null && ' It is not published yet, so visitors do not see it.'}
      </p>
      {fields.map((field) => (
        <Field key={field.id + field.key} field={field} value={own[field.id]?.[field.key]} canEdit={canEdit}
          save={(value) => save(withOwn(own, field, value))} />
      ))}
      <div class="part-actions">
        <a class="g-button g-button--secondary" href={`?page=${encodeURIComponent(part.id)}#design`}>Edit the shared part</a>
        <button type="button" class="g-button g-button--secondary" disabled={!canEdit || !root || !part.blocks?.length}
          onClick={() => {
            const { patch, id } = toSections(root!, node, part);
            store.apply(patch);
            store.select(id);
          }}>
          Use as a normal section
        </button>
      </div>
    </details>
  );
}

function Field({ field, value, canEdit, save }: { field: OwnField; value?: string; canEdit: boolean; save: (value: string) => void }) {
  const id = useId();
  const [typed, type] = useState<string>();
  const [Picker, setPicker] = useState<typeof import('../media/MediaPicker').MediaPicker | null>(null);
  const label = `${blockName(field.kind)}: ${LABELS[field.key].toLowerCase()}`;
  const problem = typed?.trim() ? hrefError(typed) : null;
  const reset = value !== undefined && canEdit && (
    <button type="button" class="d-link" aria-label={`Use what the part says for ${label}`} onClick={() => (type(undefined), save(''))}>
      Use what the part says
    </button>
  );
  if (field.key === 'src') {
    return (
      <div class="part-field">
        <span>{label}</span>
        <button type="button" class="g-button g-button--secondary" aria-label={`Choose another picture for ${label}`} disabled={!canEdit}
          onClick={() => void loadMediaPicker().then((m) => setPicker(() => m.MediaPicker))}>
          Choose another picture
        </button>
        {reset}
        {Picker && <Picker onClose={() => setPicker(null)} onPick={(image) => (setPicker(null), save(image.src))} />}
      </div>
    );
  }
  if (field.rich && field.kind === 'text') {
    return (
      <div class="part-field">
        <RichTextField label={label} value={value ?? field.shared} bare disabled={!canEdit} onChange={save} />
        {reset}
      </div>
    );
  }
  const words = (text: string) => (field.rich ? wordsOf(text) : text);
  return (
    <div class="part-field">
      <label for={id}>{label}</label>
      <textarea id={id} class="g-input" data-doc-input rows={field.key === 'text' && field.kind === 'text' ? 3 : 1} disabled={!canEdit}
        placeholder={words(field.shared)} value={typed ?? words(value ?? '')} aria-invalid={!!problem} aria-describedby={problem ? id + '-why' : undefined}
        onInput={(e) => {
          const next = e.currentTarget.value;
          if (field.key !== 'href') return save(field.rich ? escaped(next) : next);
          type(next);
          if (!next.trim() || !hrefError(next)) save(next.trim());
        }}
        onBlur={() => !problem && type(undefined)} />
      {problem && <small id={id + '-why'} role="alert">{problem}</small>}
      {reset}
    </div>
  );
}
