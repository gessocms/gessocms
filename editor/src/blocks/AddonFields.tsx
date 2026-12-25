import { useEffect, useId, useState } from 'preact/hooks';
import type { MediaItem } from '../media/api';
import { loadMediaPicker } from '../media/load';
import { hrefError } from '../panels/design/content';
import { host } from '../panels/design/host';
import type { Node } from '../state';
import { can } from '../state/role';
import { LoadError, useLoaded } from '../ui/loaded';
import { loadAddonBlocks, type AddonField, type Value, type Values } from './addons';
import { SettingField } from './SettingField';
import './blocks.css';
import './addon-fields.css';
import { t } from '../words';

export type AddonNode = Extract<Node, { kind: 'addon' }>;

type Picker = typeof import('../media/MediaPicker').MediaPicker;

/** The most that a page keeps in one list. */
const MOST = 100;

/** Only what the block has a field for: an older version of the add-on may have had others. */
export function fitting(fields: AddonField[], values: Values): Values {
  const kept = fields.flatMap(({ id, type, fields: inner = [] }): [string, Value][] => {
    const value = values[id];
    if (!value) return [];
    return [[id, type === 'list' && value.list ? { list: value.list.map((entry) => fitting(inner, entry)) } : value]];
  });
  return Object.fromEntries(kept);
}

function Link({ name, value, onChange }: { name: string; value: string; onChange: (value: string) => void }) {
  const [typed, type] = useState(value);
  useEffect(() => type(value), [value]);
  const id = useId();
  const problem = typed.trim() ? hrefError(typed) : null;
  return (
    <>
      <label class="d-row">
        <span>{name}</span>
        <input class="g-input" data-doc-input inputMode="url" maxLength={2048} value={typed} aria-invalid={problem ? true : undefined} aria-describedby={problem ? id : undefined}
          onInput={(e) => {
            const now = e.currentTarget.value;
            type(now);
            if (!now.trim() || !hrefError(now)) onChange(now.trim());
          }} />
      </label>
      {problem && <p class="d-hint" role="alert" id={id}>{problem}</p>}
    </>
  );
}

function Picture({ name, value, onChange }: { name: string; value?: Value; onChange: (value?: Value) => void }) {
  const [Library, open] = useState<Picker | null>(null);
  const [failed, fail] = useState(false);
  return (
    <>
      <div class="d-row">
        <span>{name}</span>
        <span class="own-file">
          <button type="button" class="d-link" aria-label={value?.src ? t('blocks.OwnFields.change', { name: name.toLowerCase() }) : t('blocks.OwnFields.choose', { name: name.toLowerCase() })}
            onClick={() => loadMediaPicker().then((m) => (fail(false), open(() => m.MediaPicker)), () => fail(true))}>{value?.src ? t('blocks.OwnFields.change_2') : t('blocks.OwnFields.choose_2')}</button>
          {value?.src && <button type="button" class="d-link" aria-label={t('blocks.OwnFields.remove', { name: name.toLowerCase() })} onClick={() => onChange()}>{t('blocks.OwnFields.remove_2')}</button>}
        </span>
      </div>
      {value?.src && (
        <label class="d-row">
          <span>{t('blocks.AddonFields.what_it_shows')}</span>
          <input class="g-input" data-doc-input maxLength={300} value={value.alt ?? ''} onInput={(e) => onChange({ src: value.src, alt: e.currentTarget.value })} />
        </label>
      )}
      {failed && <p class="d-hint" role="alert">{t('blocks.OwnFields.couldnt_open_the_library_try')}</p>}
      {Library && <Library kind="image" onClose={() => open(null)} onChoose={(file: MediaItem) => {
        onChange({ src: file.src, alt: file.alt ?? '' });
        open(null);
      }} />}
    </>
  );
}

function One({ field, value, onChange }: { field: AddonField; value?: Value; onChange: (value?: Value) => void }) {
  const { name, type } = field;
  if (type === 'link') return <Link name={name} value={value?.href ?? ''} onChange={(href) => onChange(href ? { href } : undefined)} />;
  if (type === 'picture') return <Picture name={name} value={value} onChange={onChange} />;
  if (type === 'list') return <Entries field={field} entries={value?.list ?? []} onChange={(list) => onChange({ list })} />;
  const shared = { class: 'g-input', 'data-doc-input': true, maxLength: 5000 };
  return (
    <label class="d-row">
      <span>{name}</span>
      {type === 'number'
        ? <input type="number" step="any" {...shared} value={value?.number ?? ''} onInput={({ currentTarget: { value: typed, valueAsNumber } }) => (typed === '' ? onChange() : Number.isFinite(valueAsNumber) && onChange({ number: valueAsNumber }))} />
        : field.lines ? <textarea rows={3} {...shared} value={value?.text ?? ''} onInput={(e) => onChange({ text: e.currentTarget.value })} />
          : <input {...shared} value={value?.text ?? ''} onInput={(e) => onChange({ text: e.currentTarget.value })} />}
    </label>
  );
}

function Entries({ field, entries, onChange }: { field: AddonField; entries: Values[]; onChange: (entries: Values[]) => void }) {
  const [open, show] = useState<number>();
  const inner = field.fields ?? [];
  const words = (entry: Values, at: number) => {
    const said = inner.map(({ id }) => entry[id]?.text?.trim()).find(Boolean);
    return said || t('blocks.AddonFields.entry', { number: at + 1 });
  };
  const move = (at: number, by: number) => {
    const next = [...entries];
    next.splice(at + by, 0, ...next.splice(at, 1));
    onChange(next);
    show(at + by);
  };
  return (
    <fieldset class="addon-list">
      <legend>{field.name}</legend>
      {entries.map((entry, at) => (
        <details key={at} open={open === at} onToggle={(e) => (e.currentTarget.open ? show(at) : open === at && show(undefined))}>
          <summary>{words(entry, at)}</summary>
          {open === at && <>
            <Fields fields={inner} values={entry} onChange={(value) => onChange(entries.map((one, i) => (i === at ? value : one)))} />
            <div class="own-file">
              {at > 0 && <button type="button" class="d-link" aria-label={t('blocks.AddonFields.move_up_named', { name: words(entry, at) })} onClick={() => move(at, -1)}>{t('blocks.AddonFields.move_up')}</button>}
              {at < entries.length - 1 && <button type="button" class="d-link" aria-label={t('blocks.AddonFields.move_down_named', { name: words(entry, at) })} onClick={() => move(at, 1)}>{t('blocks.AddonFields.move_down')}</button>}
              <button type="button" class="d-link" aria-label={t('blocks.OwnFields.remove', { name: words(entry, at) })} onClick={() => (show(undefined), onChange(entries.filter((_, i) => i !== at)))}>{t('blocks.OwnFields.remove_2')}</button>
            </div>
          </>}
        </details>
      ))}
      {entries.length < MOST && <button type="button" class="d-link" onClick={() => {
        // The same fields as the others, without their words.
        onChange([...entries, Object.fromEntries(inner.filter(({ type }) => type === 'text').map(({ id }) => [id, { text: '' }]))]);
        show(entries.length);
      }}>{t('blocks.AddonFields.add_to', { name: field.name })}</button>}
    </fieldset>
  );
}

function Fields({ fields, values, onChange }: { fields: AddonField[]; values: Values; onChange: (values: Values) => void }) {
  return <>{fields.map((field) => (
    <One key={field.id} field={field} value={values[field.id]} onChange={(value) => {
      const { [field.id]: _, ...rest } = values;
      onChange(value ? { ...values, [field.id]: value } : rest);
    }} />
  ))}</>;
}

/** What somebody can say in a block of an add-on. Loaded on demand as `assets/addonFields.js`. */
export function AddonFields({ node, canEdit }: { node: AddonNode; canEdit: boolean }) {
  const site = host().useDoc((s) => s.page?.siteId) ?? '';
  const all = useLoaded(() => loadAddonBlocks(site), [site]);
  if (all.error) return <LoadError retry={all.reload}>{t('blocks.AddonFields.couldnt_load')}</LoadError>;
  if (!all.value) return <p class="d-hint" role="status">{t('blocks.AddonFields.loading')}</p>;
  const { block, options = {} } = node.props;
  const spec = all.value.find((one) => one.block === block);
  if (!spec) return <p class="d-note">{t('blocks.AddonFields.not_installed', { name: block.split('/')[0] })}</p>;
  const { store } = host();
  const values = fitting(spec.fields, node.props.fields ?? {});
  return (
    <>
      <details class="d-sec" open>
        <summary>{spec.name}</summary>
        <fieldset class="own-fields" disabled={!canEdit}>
          <Fields key={node.id} fields={spec.fields} values={values} onChange={(next) => store.apply([{ op: 'set', id: node.id, prop: 'fields', value: next }])} />
          <p class="d-note">{t('blocks.AddonFields.comes_from', { name: spec.addon })}</p>
        </fieldset>
      </details>
      {spec.options.length > 0 && can('design') && (
        <details class="d-sec" open>
          <summary>{t('blocks.AddonFields.look')}</summary>
          <fieldset class="own-fields" disabled={!canEdit}>
            {spec.options.map((one) => (
              <SettingField key={one.id} class="d-row" setting={one} value={options[one.id]} onChange={(value) => {
                const next = Object.fromEntries(Object.entries({ ...options, [one.id]: value }).filter(([id, now]) => spec.options.some((each) => each.id === id && each.start !== now)));
                store.apply([Object.keys(next).length ? { op: 'set', id: node.id, prop: 'options', value: next } : { op: 'unset', id: node.id, prop: 'options' }]);
              }} />
            ))}
          </fieldset>
        </details>
      )}
    </>
  );
}
