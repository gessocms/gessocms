import { useRef, useState } from 'preact/hooks';
import { RequestError } from '../api/request';
import { withApproval } from '../pages/approvals';
import { isRecord } from '../state/guards';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors, type FieldErrors } from '../ui/fieldErrors';
import { moved, useFocusNext, useSortable } from '../ui/sortable';
import { differs, useUnsaved } from '../ui/unsaved';
import { createField, patchField } from './api';
import { useCollections } from './collectionList';
import { FieldControl, type FormContext } from './FieldControl';
import { cleanOptions, conversionNote, draftOf, inputOf, keyOf, limitNames, newDraft, retype, takes, typesFor, type Draft } from './fieldDraft';
import { CROSS, GRIP, Icon, PLUS } from './Icon';
import { itemUrl, lower, NO_NAMES, typeOf, type Collection, type Field, type FieldOptions, type FieldType, type SubField } from './model';
import { TypeList } from './Schema';

interface Conversion {
  converted: number;
  lost: number;
  examples: { itemId: string; title: string; value: unknown }[];
}
const conversionOf = (cause: unknown): Conversion | undefined =>
  cause instanceof RequestError && isRecord(cause.body.conversion) ? (cause.body.conversion as unknown as Conversion) : undefined;

export function FieldForm({ siteId, collection, field, type, close, saved, back, remove }: {
  siteId: string;
  collection: Collection;
  /** The field to change, or the kind of a new one. */
  field?: Field;
  type?: FieldType;
  close: () => void;
  saved: (name: string) => void;
  back?: () => void;
  remove?: () => void;
}) {
  const [first] = useState(() => (field ? draftOf(field) : newDraft(type!)));
  const [draft, set] = useState(first);
  const [busy, wait] = useState(false);
  const [loss, lose] = useState<Conversion>();
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, first));
  async function save(accept = false) {
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      const body = inputOf(draft);
      const send = (extra?: Record<string, string>) =>
        field ? patchField(field.id, { ...body, ...(accept && { accept_loss: true }) }, extra) : createField(collection.id, body, extra);
      const made = await withApproval('manageSchema', null, send);
      if (!made) return;
      done();
      saved(made.value.name);
    } catch (cause) {
      const found = conversionOf(cause);
      if (found) lose(found);
      else {
        lose(undefined);
        errors.fail(cause);
      }
    } finally {
      wait(false);
    }
  }
  if (loss) {
    return (
      <Dialog title="Some values would be lost" onDismiss={() => busy || lose(undefined)}>
        <p>
          As {lower(typeOf(draft.type).name)}, {loss.lost === 1 ? 'one value' : `${loss.lost.toLocaleString()} values`} of {draft.name} cannot stay whole.
          {loss.converted > loss.lost && ` ${(loss.converted - loss.lost).toLocaleString()} others can.`}
        </p>
        <table class="loss">
          <caption class="sr-only">Values that would be lost</caption>
          <thead><tr><th>Item</th><th>What it holds now</th></tr></thead>
          <tbody>
            {loss.examples.map((e, i) => (
              <tr key={i}>
                <td><a href={itemUrl(e.itemId)} target="_blank">{e.title}</a></td>
                <td>{typeof e.value === 'string' ? e.value.slice(0, 160) : JSON.stringify(e.value).slice(0, 160)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {loss.lost > loss.examples.length && <p>And {(loss.lost - loss.examples.length).toLocaleString()} more.</p>}
        <p>They are changed in drafts and on the site. It cannot be undone.</p>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={() => lose(undefined)}>Go back</Button>
          <Button variant="danger" disabled={busy} onClick={() => void save(true)}>{busy ? 'Converting…' : 'Convert and lose them'}</Button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title={field ? field.name : `New field: ${lower(typeOf(draft.type).name)}`} class="field-form" onDismiss={() => !busy && mayClose() && close()}>
      <form class="stack" onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}>
        <FieldInputs siteId={siteId} draft={draft} set={set} errors={errors} busy={busy} was={field} focus />
        {errors.rest()}
        <div class="confirm-actions">
          {remove && <Button variant="danger" class="is-left" disabled={busy} onClick={() => mayClose() && remove()}>Delete field</Button>}
          {back && <Button class="is-left" disabled={busy} onClick={() => mayClose() && back()}>Another kind</Button>}
          <Button disabled={busy} onClick={() => mayClose() && close()}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={busy || !draft.name.trim()}>{busy ? 'Saving…' : field ? 'Save field' : 'Add field'}</Button>
        </div>
      </form>
    </Dialog>
  );
}

function FieldInputs({ siteId, draft, set, errors, busy, was, inside = false, focus = false }: {
  siteId: string;
  draft: Draft;
  set: (next: Draft) => void;
  errors: FieldErrors;
  busy: boolean;
  /** The field as it is saved. */
  was?: Field;
  /** One of the fields of a row. */
  inside?: boolean;
  focus?: boolean;
}) {
  const { type, options } = draft;
  const change = (next: Partial<Draft>) => set({ ...draft, ...next });
  const option = (next: FieldOptions) => change({ options: { ...options, ...next } });
  const can = (name: keyof FieldOptions) => takes(type, name, inside);
  const at = (name: string) => (inside ? {} : errors.at(name));
  const note = (name: string) => (inside ? null : errors.note(name));
  const limits = limitNames(type, options.multiple);
  const collections = useCollections(siteId);
  const number = (raw: string) => (raw.trim() === '' || Number.isNaN(Number(raw)) ? undefined : Number(raw));
  const key = keyOf(draft);
  return (
    <>
      <label>
        Name
        <Input required autofocus={focus} maxLength={64} value={draft.name} disabled={busy} placeholder={typeOf(type).name}
          onInput={(e) => change({ name: e.currentTarget.value })} {...at('name')} />
        {note('name')}
      </label>
      {was && typesFor(was.type).length > 1 && (
        <label>
          Kind
          <Select value={type} disabled={busy} onChange={(e) => {
            const next = e.currentTarget.value as FieldType;
            set(next === was.type ? { ...draftOf(was), name: draft.name, help: draft.help, required: draft.required } : retype(draft, next));
          }} {...at('type')}>
            {typesFor(was.type).map((each) => <option key={each} value={each}>{typeOf(each).name}{each === was.type ? '' : ', converted'}</option>)}
          </Select>
          {type !== was.type && <small class="field-help">{conversionNote(was.type, type)} You see what would be lost before anything changes.</small>}
          {note('type')}
        </label>
      )}
      {type === 'select' && <Choices options={options} set={option} busy={busy} problem={note('options.options')} />}
      {can('multiple') && (
        <label class="check">
          <input type="checkbox" checked={!!options.multiple} disabled={busy} onChange={(e) => option({ multiple: e.currentTarget.checked || undefined, default: undefined })} />
          <span>More than one can be chosen</span>
        </label>
      )}
      {can('collection') && (
        <label>
          Points into
          <Select required value={options.collection ?? ''} disabled={busy || !collections} onChange={(e) => option({ collection: e.currentTarget.value || undefined })} {...at('options.collection')}>
            <option value="">{collections ? 'Choose a collection' : 'Loading…'}</option>
            {collections?.map((c) => <option key={c.id} value={c.slug}>{c.name}</option>)}
            {collections && options.collection && !collections.some((c) => c.slug === options.collection) && <option value={options.collection}>{options.collection} (deleted)</option>}
          </Select>
          {note('options.collection')}
        </label>
      )}
      {type === 'repeater' && !inside && <SubFields siteId={siteId} fields={options.fields ?? []} set={(fields) => option({ fields })} busy={busy} problem={note('options.fields')} />}
      <label class="check">
        <input type="checkbox" checked={draft.required} disabled={busy} onChange={(e) => change({ required: e.currentTarget.checked })} />
        <span>{inside ? 'Every row needs it' : 'Needed to publish'}{!inside && <small>A draft can be saved without it.</small>}</span>
      </label>
      {can('unique') && (
        <label class="check">
          <input type="checkbox" checked={!!options.unique} disabled={busy} onChange={(e) => option({ unique: e.currentTarget.checked || undefined })} />
          <span>No two items may have the same value</span>
        </label>
      )}
      <label>
        Help for people who write
        <Input maxLength={500} value={draft.help} disabled={busy} onInput={(e) => change({ help: e.currentTarget.value })} {...at('help')} />
        {note('help')}
      </label>
      <details class="more-fields">
        <summary>More options</summary>
        <div class="stack">
          {can('placeholder') && (
            <label>
              Example in the empty field
              <Input maxLength={64} value={options.placeholder ?? ''} disabled={busy} onInput={(e) => option({ placeholder: e.currentTarget.value })} {...at('options.placeholder')} />
              {note('options.placeholder')}
            </label>
          )}
          {limits && (
            <div class="pair">
              {(['min', 'max'] as const).map((end, i) => (
                <label key={end}>
                  {limits[i]}
                  <Input type="number" step={type === 'number' ? 'any' : 1} min={type === 'number' ? undefined : 0} value={options[end] ?? ''} disabled={busy}
                    onInput={(e) => option({ [end]: number(e.currentTarget.value) })} {...at('options.' + end)} />
                  {note('options.' + end)}
                </label>
              ))}
            </div>
          )}
          {can('pattern') && (
            <label>
              Pattern
              <Input class="mono" spellcheck={false} value={options.pattern ?? ''} placeholder="[A-Z]{2}-\d{4}" disabled={busy} onInput={(e) => option({ pattern: e.currentTarget.value })} {...at('options.pattern')} />
              <small class="field-help">A regular expression that the whole text has to match.</small>
              {note('options.pattern')}
            </label>
          )}
          {can('default') && <Default draft={draft} siteId={siteId} set={(value) => option({ default: value })} busy={busy} />}
          {note('options.default')}
          <label>
            Key
            <Input class="mono" spellcheck={false} maxLength={64} value={draft.auto ? key : draft.key} disabled={busy}
              onInput={(e) => change({ key: e.currentTarget.value, auto: !was && !e.currentTarget.value })} {...at('key')} />
            <small class="field-help">
              {was && key !== was.key ? 'All values stay, and the pages of this site follow. Programs that read the old key have to be changed.' : 'What programs call this field. It is made from the name.'}
            </small>
            {note('key')}
          </label>
        </div>
      </details>
    </>
  );
}

const PLAIN: Pick<FormContext, 'names' | 'learn' | 'problem'> = { names: NO_NAMES, learn: () => {}, problem: () => undefined };

/** What a new item starts with. */
function Default({ draft, siteId, set, busy }: { draft: Draft; siteId: string; set: (value: FieldOptions['default']) => void; busy: boolean }) {
  const { type, options } = draft;
  const time = type === 'date' || type === 'datetime';
  const now = options.default === '$now';
  const field: SubField = {
    key: 'default', name: 'A new item starts with', type,
    options: { options: cleanOptions(type, options).options, multiple: options.multiple },
  };
  return (
    <>
      {time && (
        <label class="check">
          <input type="checkbox" checked={now} disabled={busy} onChange={(e) => set(e.currentTarget.checked ? '$now' : undefined)} />
          <span>A new item starts with {type === 'date' ? 'the day' : 'the moment'} it is made</span>
        </label>
      )}
      {!now && <FieldControl field={field} path="default" value={options.default} onChange={set} form={{ ...PLAIN, siteId, readOnly: busy }} />}
    </>
  );
}

function Choices({ options, set, busy, problem }: { options: FieldOptions; set: (next: FieldOptions) => void; busy: boolean; problem: ReturnType<FieldErrors['note']> }) {
  const choices = options.options ?? [];
  const change = (next: typeof choices) => set({ options: next });
  const { list, handle, row } = useSortable(choices.length, (from, to) => change(moved(choices, from, to)));
  const box = useRef<HTMLDivElement>(null);
  const focusNext = useFocusNext();
  const [labels, showLabels] = useState(() => choices.some((c) => c.label && c.label !== c.value));
  function add(at: number, values = ['']) {
    change([...choices.slice(0, at), ...values.map((value) => ({ value })), ...choices.slice(at)]);
    focusNext(() => box.current?.querySelectorAll<HTMLInputElement>('input[data-choice]')[at + values.length - 1]);
  }
  return (
    <fieldset class="choices">
      <legend>Choices</legend>
      <div ref={box}>
        <ol ref={list as never}>
          {choices.map((choice, i) => (
            <li key={i} class={row(i)}>
              <button {...handle(i, choice.label || choice.value || `choice ${i + 1}`)}><Icon path={GRIP} /></button>
              <Input data-choice aria-label={`Choice ${i + 1}`} maxLength={200} value={labels ? choice.label ?? '' : choice.value} placeholder={labels ? 'Shown' : 'Name'} disabled={busy}
                onInput={(e) => {
                  const text = e.currentTarget.value;
                  change(choices.map((c, at) => (at === i ? (labels ? { ...c, label: text } : { ...c, value: text }) : c)));
                }}
                onPaste={(e) => {
                  // A list from a table or a text becomes one choice for each line.
                  const lines = (e.clipboardData?.getData('text/plain') ?? '').split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
                  if (lines.length < 2 || labels) return;
                  e.preventDefault();
                  change([...choices.slice(0, i), ...(choice.value ? [choice] : []), ...lines.map((value) => ({ value })), ...choices.slice(i + 1)]);
                }}
                onKeyDown={(e) => {
                  if (e.key !== 'Enter') return;
                  e.preventDefault();
                  add(i + 1);
                }} />
              {labels && (
                <Input class="mono" aria-label={`Stored value of choice ${i + 1}`} maxLength={200} value={choice.value} placeholder="Stored" disabled={busy}
                  onInput={(e) => change(choices.map((c, at) => (at === i ? { ...c, value: e.currentTarget.value } : c)))} />
              )}
              <Button variant="ghost" aria-label={`Remove ${choice.label || choice.value || `choice ${i + 1}`}`} disabled={busy || choices.length === 1} onClick={() => change(choices.filter((_, at) => at !== i))}><Icon path={CROSS} /></Button>
            </li>
          ))}
        </ol>
      </div>
      {problem}
      <div class="choices-tools">
        <Button disabled={busy || choices.length >= 200} onClick={() => add(choices.length)}><Icon path={PLUS} /> Add a choice</Button>
        <label class="check">
          <input type="checkbox" checked={labels} disabled={busy} onChange={(e) => {
            const on = e.currentTarget.checked;
            showLabels(on);
            change(choices.map((c) => (on ? { value: c.value, label: c.label || c.value } : { value: c.value })));
          }} />
          <span>Store another value than the name</span>
        </label>
      </div>
    </fieldset>
  );
}

function SubFields({ siteId, fields, set, busy, problem }: {
  siteId: string; fields: SubField[]; set: (next: SubField[]) => void; busy: boolean; problem: ReturnType<FieldErrors['note']>;
}) {
  const [open, show] = useState<number>();
  const [adding, add] = useState(false);
  const { list, handle, row } = useSortable(fields.length, (from, to) => {
    show(undefined);
    set(moved(fields, from, to));
  });
  const errors = useFieldErrors();
  const write = (at: number, draft: Draft) => {
    const { name, key, type, required, help, options } = { ...draft, key: keyOf(draft) };
    drafts.current[at] = draft;
    set(fields.map((f, i) => (i === at ? { name, key, type, ...(required && { required }), ...(help && { help }), options } : f)));
  };
  // Whether a key still follows its name is not part of the field.
  const drafts = useRef<Record<number, Draft>>({});
  return (
    <fieldset class="sub-fields">
      <legend>Fields of a row</legend>
      <ol ref={list as never}>
        {fields.map((f, i) => (
          <li key={i} class={row(i)}>
            <div>
              <button {...handle(i, f.name || `field ${i + 1}`)}><Icon path={GRIP} /></button>
              <button type="button" class="field-open" aria-expanded={open === i} onClick={() => show(open === i ? undefined : i)}>
                <Icon path={typeOf(f.type).icon} size={16} />
                <span><strong>{f.name || 'Without a name'}</strong><small>{typeOf(f.type).name}{f.required && ' · every row needs it'}</small></span>
              </button>
              <Button variant="ghost" aria-label={`Remove ${f.name || `field ${i + 1}`}`} disabled={busy} onClick={() => {
                show(undefined);
                drafts.current = {};
                set(fields.filter((_, at) => at !== i));
              }}><Icon path={CROSS} /></Button>
            </div>
            {open === i && (
              <div class="stack sub-field">
                <FieldInputs siteId={siteId} draft={drafts.current[i] ?? draftOf(f)} set={(next) => write(i, next)} errors={errors} busy={busy} inside focus />
              </div>
            )}
          </li>
        ))}
      </ol>
      {problem}
      {adding ? <TypeList not={['repeater']} choose={(type) => {
        add(false);
        const draft = newDraft(type);
        const name = typeOf(type).name;
        drafts.current = { [fields.length]: { ...draft, name } };
        set([...fields, { name, key: keyOf({ ...draft, name }), type, options: draft.options }]);
        show(fields.length);
      }} /> : <Button disabled={busy || fields.length >= 32} onClick={() => add(true)}><Icon path={PLUS} /> Add a field to the row</Button>}
    </fieldset>
  );
}
