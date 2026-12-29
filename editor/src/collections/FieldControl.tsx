import type { ComponentChildren } from 'preact';
import { messageOf } from '../api/message';
import { writingHere } from '../api/whereabouts';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { MediaItem } from '../media/api';
import { followLinks } from '../layers/target';
import { LazyParts } from '../locations/Lazy';
import { RichTextField } from '../richtext/Lazy';
import { Button, Input, Select } from '../ui/controls';
import { CROSS, DOWN, Icon, PLUS, UP } from './Icon';
import { ChosenItem, ItemSearch } from './ItemPicker';
import { MediaField } from './MediaField';
import { isEmpty, lower, rowText, same, type Choice, type Data, type Names, type SubField, type Value } from './model';
import { announce } from '../ui/notice';
import { siteZone } from '../publish/siteZone';
import { rememberZone, usualZone, zoneName, zones } from './zoneList';
import { toLocal, toUtc, zoneText } from './zones';
import { useFocusNext } from '../ui/sortable';
import './fields.css';
import { t } from '../words';

/** What the controls need to know of the form around them. */
export interface FormContext {
  siteId: string;
  /** The entry that it writes, when it writes one. */
  item?: { id: string; collection: string };
  names: Names;
  learn: (found: { refs?: Choice[]; media?: MediaItem[] }) => void;
  /** What is wrong with a value, by its place: `title`, `steps[2].name`. */
  problem: (path: string) => string | undefined;
  readOnly: boolean;
  /** Who else writes in a field right now, and in which paragraph of it. */
  writers?: (path: string) => { name: string; paragraph?: number }[];
  /** The cursor went to another paragraph of a text. */
  writes?: (path: string, paragraph: number) => void;
  /** Pictures inside a text that are still being sent. */
  uploading?: (path: string, count: number) => void;
}

interface Props {
  field: SubField;
  /** Where the value is in the item. */
  path: string;
  value: Value | undefined;
  /** `before` is what an article showed until now. */
  onChange: (value: Value | undefined, before?: string) => void;
  form: FormContext;
  /** What there is to do beside the value. */
  children?: ComponentChildren;
}

const idOf = (path: string) => 'field-' + path.replace(/\W+/g, '-');

/**
 * The links for calls and mail follow what they say. The text keeps the ones it has while somebody writes,
 * so neither the cursor nor Undo is lost to it.
 */
function Article({ value, onChange, ...props }: Parameters<typeof RichTextField>[0]) {
  const said = useRef(new Map<string, string>());
  const last = useRef({ written: '', stored: '' });
  return (
    <RichTextField {...props} value={value === last.current.stored ? last.current.written : value} onChange={(written, before) => {
      const stood = before === last.current.written ? last.current.stored : before;
      const stored = followLinks(said.current, value, written);
      last.current = { written, stored };
      onChange(stored, stood);
    }} />
  );
}

/** Said before anybody else types there, so that two people do not start on the same words. */
export function WritingHere({ writers = [] }: { writers?: { name: string }[] }) {
  return writers.length ? <span class="field-writers" role="status">{writingHere(writers.map(({ name }) => name))}</span> : null;
}

/** A field with its name, its help and what is wrong with it. */
export function FieldControl(props: Props) {
  const { field, path, value, onChange, form } = props;
  const id = idOf(path);
  const problem = form.problem(path);
  const said = [field.help && `${id}-help`, problem && `${id}-problem`].filter(Boolean).join(' ') || undefined;
  if (field.type === 'richtext') {
    return (
      <div class="item-field is-wide" data-field={path}>
        <Article
          label={field.name}
          value={typeof value === 'string' ? value : ''}
          onChange={(html, before) => onChange(html || undefined, before)}
          writers={form.writers?.(path)}
          onPlace={(paragraph) => form.writes?.(path, paragraph)}
          onUploading={(count) => form.uploading?.(path, count)}
          placeholder={form.readOnly ? t('collections.FieldControl.nothing_here_yet') : field.options?.placeholder}
          required={field.required}
          disabled={form.readOnly}
          error={problem}
        />
        {field.help && <small id={`${id}-help`} class="field-help">{field.help}</small>}
      </div>
    );
  }
  const alone = field.type === 'bool';
  const group = field.type === 'repeater' || (field.type === 'select' && !!field.options?.multiple);
  const label = <>{field.name}{field.required && <span class="required" title={t('collections.FieldControl.needed_to_publish')}> *</span>}</>;
  const body = <Control {...props} id={id} describedBy={said} invalid={!!problem} />;
  const notes = (
    <>
      <WritingHere writers={form.writers?.(path)} />
      {field.help && <small id={`${id}-help`} class="field-help">{field.help}</small>}
      {problem && <span id={`${id}-problem`} class="field-error">{problem}</span>}
    </>
  );
  return group ? (
    <fieldset class="item-field" data-field={path} aria-describedby={said}>
      <legend>{label}</legend>
      {notes}
      {body}
    </fieldset>
  ) : (
    <div class={alone ? 'item-field is-switch' : 'item-field'} data-field={path}>
      {alone && body}
      <label for={id}>{label}</label>
      {!alone && body}
      {notes}
      {props.children}
    </div>
  );
}

type ControlProps = Props & { id: string; describedBy?: string; invalid: boolean };

function Control({ field, path, value, onChange, form, id, describedBy, invalid }: ControlProps) {
  const { options = {} } = field;
  const text = typeof value === 'string' ? value : '';
  const common = {
    id,
    disabled: form.readOnly,
    'aria-invalid': invalid || undefined,
    'aria-describedby': describedBy,
    'aria-required': field.required || undefined,
  };
  const typed = (event: { currentTarget: { value: string } }) => onChange(event.currentTarget.value || undefined);
  const { names, learn } = form;
  switch (field.type) {
    case 'longtext':
      return <TextArea {...common} value={text} placeholder={options.placeholder} rows={3} change={onChange} />;
    case 'number':
      return <NumberInput {...common} value={value} placeholder={options.placeholder} change={onChange} />;
    case 'bool':
      return <input {...common} type="checkbox" role="switch" checked={value === true} onChange={(e) => onChange(e.currentTarget.checked)} />;
    case 'date':
      return <DateInput {...common} type="date" value={text} change={(day) => onChange(day || undefined)} />;
    case 'datetime':
      return <Moment {...common} name={field.name} value={text} change={onChange} />;
    case 'select':
      return options.multiple
        ? <ManyChoices {...common} choices={options.options ?? []} value={value} change={onChange} />
        : (
          <Select {...common} value={text} onChange={typed}>
            <option value="">{options.placeholder || t('collections.FieldControl.none')}</option>
            {text && !options.options?.some((o) => o.value === text) && <option value={text}>{t('collections.FieldControl.no_longer_a_choice', { text })}</option>}
            {options.options?.map((o) => <option key={o.value} value={o.value}>{o.label || o.value}</option>)}
          </Select>
        );
    case 'image':
    case 'file':
    case 'gallery': {
      const ids = field.type === 'gallery' ? (Array.isArray(value) ? value.map(String) : []) : text ? [text] : [];
      return (
        <MediaField id={id} name={field.name} describedBy={describedBy} disabled={form.readOnly} several={field.type === 'gallery'} anyKind={field.type === 'file'}
          value={ids} files={names.media} learn={(item) => learn({ media: [item] })}
          onChange={(next) => onChange(field.type === 'gallery' ? (next.length ? next : undefined) : next[0])} />
      );
    }
    case 'ref':
    case 'multiref': {
      const several = field.type === 'multiref';
      const ids = several ? (Array.isArray(value) ? value.map(String) : []) : text ? [text] : [];
      const set = (next: string[]) => onChange(several ? (next.length ? next : undefined) : next[0]);
      return (
        <div class="reference">
          {ids.length > 0 && (
            <span class="chosen-list">
              {ids.map((ref) => (
                <ChosenItem key={ref} id={ref} choice={names.refs.get(ref)} disabled={form.readOnly} remove={() => set(ids.filter((other) => other !== ref))} />
              ))}
            </span>
          )}
          {!form.readOnly && (several || !ids.length) && (
            <ItemSearch id={id} siteId={form.siteId} slug={options.collection ?? ''} label={field.name} not={ids} invalid={invalid} describedBy={describedBy}
              onPick={(choice) => {
                learn({ refs: [choice] });
                set(several ? [...ids, choice.id] : [choice.id]);
              }}
              onEmptyBack={several && ids.length && names.refs.get(ids.at(-1)!)?.state !== 'outside' ? () => set(ids.slice(0, -1)) : undefined} />
          )}
          {form.readOnly && !ids.length && <p class="muted">{t('collections.FieldControl.none')}</p>}
        </div>
      );
    }
    case 'color':
      return (
        <span class="color-field">
          <input type="color" aria-label={t('collections.FieldControl.pick', { name: lower(field.name) })} disabled={form.readOnly} value={/^#[0-9a-f]{6}$/i.test(text) ? text : '#000000'} onInput={typed} />
          <Input {...common} value={text} placeholder={options.placeholder || '#1a73e8'} spellcheck={false} onInput={typed} />
        </span>
      );
    case 'repeater':
      return <Rows field={field} path={path} value={value} onChange={onChange} form={form} id={id} />;
    case 'json':
      if (form.item && path === 'parts') {
        return (
          <LazyParts siteId={form.siteId} item={form.item.id} collection={form.item.collection} value={value} onChange={onChange} disabled={form.readOnly}>
            <JsonInput {...common} value={value} change={onChange} />
          </LazyParts>
        );
      }
      return <JsonInput {...common} value={value} change={onChange} />;
    default:
      // Those that ask for a time of day get the clock of the browser, and never have to guess how it is written.
      if (options.pattern === CLOCK) return <Clock {...common} value={text} placeholder={options.placeholder} change={onChange} />;
      return (
        <Input {...common} {...(KINDS[field.type] ?? { type: 'text' })} value={text}
          placeholder={options.placeholder || (field.type === 'url' ? 'https://' : undefined)} onInput={typed} />
      );
  }
}

/** What a field accepts that holds a time of day. */
const CLOCK = '([01][0-9]|2[0-3]):[0-5][0-9]';

/** Phones show the keyboard that fits. */
const KINDS: Partial<Record<SubField['type'], { type: 'url' } | { type: 'email' }>> = { url: { type: 'url' }, email: { type: 'email' } };

interface Plain<T> {
  id: string;
  disabled: boolean;
  'aria-invalid'?: boolean;
  'aria-describedby'?: string;
  'aria-required'?: boolean;
  value: T;
  change: (value: Value | undefined) => void;
}

/** A text of several lines that grows with what is in it. */
export function TextArea({ change, value, class: name = '', ...props }: Plain<string> & {
  placeholder?: string; rows?: number; class?: string; maxLength?: number; onKeyDown?: (event: KeyboardEvent) => void; 'aria-label'?: string;
}) {
  const area = useRef<HTMLTextAreaElement>(null);
  const fit = () => {
    const el = area.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = el.scrollHeight + 2 + 'px';
  };
  useLayoutEffect(fit, [value]);
  useEffect(() => {
    const watch = new ResizeObserver(([entry]) => {
      if (entry.contentRect.width !== wide.current) fit();
      wide.current = entry.contentRect.width;
    });
    if (area.current) watch.observe(area.current);
    return () => watch.disconnect();
  }, []);
  const wide = useRef(0);
  return <textarea {...props} ref={area} class={`g-input ${name}`} value={value} onInput={(e) => change(e.currentTarget.value || undefined)} />;
}

/** Text of a control that is only sometimes a value, such as `-` on the way to `-5`. */
function useDraft(value: Value | undefined, write: (value: Value | undefined) => string) {
  const [draft, set] = useState(() => write(value));
  const sent = useRef(value);
  useLayoutEffect(() => {
    if (same(sent.current, value)) return;
    sent.current = value;
    set(write(value));
  }, [value]);
  return { draft, set, sent };
}

const numberOf = (text: string): number | undefined => {
  const plain = text.trim().replace(/\s/g, '').replace(/^(-?\d+),(\d+)$/, '$1.$2');
  return /^-?(\d+\.?\d*|\.\d+)$/.test(plain) && Number.isFinite(Number(plain)) ? Number(plain) : undefined;
};

function NumberInput({ change, value, ...props }: Plain<Value | undefined> & { placeholder?: string }) {
  const { draft, set, sent } = useDraft(value, (v) => (v === undefined || v === null ? '' : String(v)));
  const [wrong, flag] = useState(false);
  return (
    <>
      <Input {...props} inputMode="decimal" autocomplete="off" value={draft} aria-invalid={props['aria-invalid'] || wrong || undefined}
        onInput={(e) => {
          const next = e.currentTarget.value;
          set(next);
          const number = numberOf(next);
          if (next.trim() && number === undefined) return;
          flag(false);
          sent.current = number;
          change(number);
        }}
        onBlur={() => flag(!!draft.trim() && numberOf(draft) === undefined)} />
      {wrong && <span class="field-error" role="alert">{t('collections.FieldControl.this_is_not_a_number')}</span>}
    </>
  );
}

function JsonInput({ change, value, ...props }: Plain<Value | undefined>) {
  const { draft, set, sent } = useDraft(value, (v) => (v === undefined || v === null ? '' : JSON.stringify(v, null, 2)));
  const [wrong, flag] = useState('');
  return (
    <>
      <TextArea {...props} class="mono" value={draft} rows={4}
        change={(next) => {
          const text = typeof next === 'string' ? next : '';
          set(text);
          try {
            const parsed: Value | undefined = text.trim() ? JSON.parse(text) : undefined;
            flag('');
            sent.current = parsed;
            change(parsed);
          } catch (cause) {
            flag(messageOf(cause));
          }
        }} />
      {wrong && <span class="field-error" role="status">{t('collections.FieldControl.not_saved_until_it_is', { wrong })}</span>}
    </>
  );
}

/** A time of day. One that was written in another way is shown as it is, until somebody corrects it. */
function Clock({ placeholder, ...props }: Plain<string> & { placeholder?: string }) {
  const [odd] = useState(() => !!props.value && !new RegExp(`^${CLOCK}$`).test(props.value));
  const { change, ...input } = props;
  return odd
    ? <Input {...input} type="text" placeholder={placeholder} onInput={(event) => change(event.currentTarget.value || undefined)} />
    : <DateInput {...props} type="time" change={(next) => change(next || undefined)} />;
}

/** A browser clears a date while one of its parts is being typed. That is not a wish to empty the field. */
function DateInput({ change, value, type, ...props }: Plain<string> & { type: 'date' | 'datetime-local' | 'time'; 'aria-label'?: string }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <span class="date-field">
      <Input {...props} ref={input} type={type} value={value}
        onInput={(e) => {
          const next = e.currentTarget.value;
          // A year is typed digit by digit: 0002, 0020, 0202, 2026.
          if (next && (type === 'time' || Number(next.slice(0, 4)) >= 1000)) change(next);
        }}
        onBlur={(e) => {
          if (e.currentTarget.validity.badInput) e.currentTarget.value = value;
          else if (!e.currentTarget.value && value) change('');
        }} />
      {value && !props.disabled && (
        <Button variant="ghost" aria-label={type === 'time' ? t('collections.FieldControl.clear_the_time') : t('collections.FieldControl.clear_the_date')} onClick={() => {
          change('');
          input.current?.focus();
        }}><Icon path={CROSS} size={14} /></Button>
      )}
    </span>
  );
}

function Moment({ change, value, name, ...props }: Plain<string> & { name: string }) {
  const [zone, setZone] = useState(() => usualZone(siteZone()));
  const [switched, turn] = useState(false);
  const at = value ? Date.parse(value) : Date.now();
  return (
    <span class="moment-field">
      <DateInput {...props} type="datetime-local" value={value ? toLocal(value, zone) : ''}
        change={(local) => {
          turn(false);
          change(typeof local === 'string' && local ? toUtc(local, zone) : undefined);
        }} />
      <Select aria-label={t('collections.FieldControl.time_zone_of', { name: lower(name) })} value={zone} disabled={props.disabled}
        onChange={(e) => {
          setZone(e.currentTarget.value);
          turn(!!value);
          rememberZone(e.currentTarget.value);
        }}>
        {zones(zone).map((each) => <option key={each} value={each}>{each === zone ? zoneName(each, at) : zoneText(each)}</option>)}
      </Select>
      {switched && value && <small class="field-help" role="status">{t('collections.FieldControl.the_same_moment_on_the', { zone: zoneText(zone) })}</small>}
    </span>
  );
}

function ManyChoices({ id, disabled, choices, value, change }: Plain<Value | undefined> & { choices: { value: string; label?: string }[] }) {
  const chosen = Array.isArray(value) ? value.map(String) : [];
  const gone = chosen.filter((each) => !choices.some((c) => c.value === each)).map((each) => ({ value: each, label: t('collections.FieldControl.no_longer_a_choice_2', { each }) }));
  return (
    <div class="many-choices">
      {[...choices, ...gone].map((choice, i) => (
        <label key={choice.value}>
          <input id={i ? undefined : id} type="checkbox" disabled={disabled} checked={chosen.includes(choice.value)}
            onChange={(e) => {
              const on = new Set(chosen);
              if (e.currentTarget.checked) on.add(choice.value);
              else on.delete(choice.value);
              // In the order of the field, not in that of the clicks.
              const next = [...choices, ...gone].map((c) => c.value).filter((each) => on.has(each));
              change(next.length ? next : undefined);
            }} />
          <span>{choice.label || choice.value}</span>
        </label>
      ))}
    </div>
  );
}

let made = 0;
/** Rows of a list, each with fields of its own. */
function Rows({ field, path, value, onChange, form, id }: Props & { id: string }) {
  const rows = Array.isArray(value) ? value.filter((row): row is Data => !!row && typeof row === 'object' && !Array.isArray(row)) : [];
  const fields = field.options?.fields ?? [];
  // Names that stay with a row when it moves, so the cursor and the fields inside do too.
  const keys = useRef<number[]>([]);
  while (keys.current.length < rows.length) keys.current.push(++made);
  keys.current.length = rows.length;
  const [open, setOpen] = useState<ReadonlySet<number>>(() => new Set(rows.length <= 4 ? keys.current : []));
  const list = useRef<HTMLOListElement>(null);
  const focusNext = useFocusNext();
  const set = (next: Data[]) => onChange(next.length ? next : undefined);
  const toggle = (key: number, on: boolean) => setOpen((old) => {
    if (old.has(key) === on) return old;
    const next = new Set(old);
    if (on) next.add(key);
    else next.delete(key);
    return next;
  });
  function insert(at: number, row: Data) {
    const key = ++made;
    keys.current.splice(at, 0, key);
    toggle(key, true);
    set([...rows.slice(0, at), row, ...rows.slice(at)]);
    focusNext(() => (list.current?.children.length === rows.length + 1 ? list.current.children[at].querySelector<HTMLElement>('input, textarea, select, [contenteditable=true]') : null));
  }
  function move(from: number, to: number) {
    if (to < 0 || to >= rows.length) return;
    const next = [...rows];
    next.splice(to, 0, ...next.splice(from, 1));
    keys.current.splice(to, 0, ...keys.current.splice(from, 1));
    set(next);
    focusNext(() => list.current?.children[to]?.querySelector<HTMLElement>('summary'));
  }
  const latest = useRef({ rows, insert });
  latest.current = { rows, insert };
  function remove(at: number) {
    const row = rows[at];
    keys.current.splice(at, 1);
    set(rows.filter((_, i) => i !== at));
    if (rowText(field, row, form.names)) {
      announce({
        text: t('collections.FieldControl.row_was_removed_from', { value: at + 1, name: field.name }),
        action: { label: t('collections.FieldControl.undo'), run: () => latest.current.insert(Math.min(at, latest.current.rows.length), row) },
      });
    }
  }
  const max = field.options?.max;
  return (
    <div class="rows-field">
      <ol ref={list}>
        {rows.map((row, i) => {
          const key = keys.current[i];
          const called = rowText(field, row, form.names);
          const wrong = fields.some((sub) => form.problem(`${path}[${i}].${sub.key}`));
          return (
            <li key={key}>
              <details open={open.has(key) || wrong} onToggle={(e) => toggle(key, e.currentTarget.open)}>
                <summary onKeyDown={(e) => {
                  if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') || form.readOnly) return;
                  e.preventDefault();
                  move(i, i + (e.key === 'ArrowUp' ? -1 : 1));
                }}>
                  <span class="row-number">{i + 1}</span>
                  <span class="row-text">{called || t('collections.FieldControl.empty')}</span>
                </summary>
                <div class="row-fields">
                  {fields.map((sub) => (
                    <FieldControl key={sub.key} field={sub} path={`${path}[${i}].${sub.key}`} value={row[sub.key]} form={form}
                      onChange={(next) => {
                        const changed = { ...row };
                        if (next === undefined) delete changed[sub.key];
                        else changed[sub.key] = next;
                        set(rows.map((other, at) => (at === i ? changed : other)));
                      }} />
                  ))}
                </div>
              </details>
              {!form.readOnly && (
                <span class="row-tools">
                  <Button variant="ghost" aria-label={t('collections.FieldControl.move_row_up', { value: i + 1 })} disabled={!i} onClick={() => move(i, i - 1)}><Icon path={UP} /></Button>
                  <Button variant="ghost" aria-label={t('collections.FieldControl.move_row_down', { value: i + 1 })} disabled={i === rows.length - 1} onClick={() => move(i, i + 1)}><Icon path={DOWN} /></Button>
                  <Button variant="ghost" aria-label={t('collections.FieldControl.remove_row', { value: i + 1 })} onClick={() => remove(i)}><Icon path={CROSS} /></Button>
                </span>
              )}
            </li>
          );
        })}
      </ol>
      {!rows.length && form.readOnly && <p class="muted">{t('collections.FieldControl.none')}</p>}
      {!form.readOnly && (
        <Button id={id} disabled={max !== undefined && rows.length >= max} onClick={() => insert(rows.length, startRow(fields))}>
          <Icon path={PLUS} /> {t('collections.FieldControl.add_a_row')}
          <span class="sr-only"> {t('collections.FieldControl.to', { name: field.name })}</span>
        </Button>
      )}
    </div>
  );
}

function startRow(fields: SubField[]): Data {
  const row: Data = {};
  for (const { key, options } of fields) {
    if (options && !isEmpty(options.default) && options.default !== '$now') row[key] = options.default!;
  }
  return row;
}
