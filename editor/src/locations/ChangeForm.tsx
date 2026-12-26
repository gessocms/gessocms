import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { FieldControl, type FormContext } from '../collections/FieldControl';
import { newItemId } from '../collections/ids';
import { NO_NAMES, type Names } from '../collections/model';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Field } from '../ui/kit';
import { useLoaded } from '../ui/loaded';
import { useUnsaved } from '../ui/unsaved';
import { t } from '../words';
import { ALL, live, read, send, type Act, type Change, type Look, type Mode, type NewChange, type Offers, type Overview, type Place, type Where as At } from './model';
import { named, textOf } from './say';
import { SectionForm } from './SectionForm';
import { isSaid, Places, Where } from './Where';

/** One change for as many locations as somebody chooses: what, where, when, a look at what happens, and out. */
export function ChangeForm({ siteId, all, where: first = ALL, act: given, old, close, done }: {
  siteId: string;
  all: Overview;
  where?: At;
  /** What to change, when that is known already. */
  act?: Act;
  /** One that is there already: with its id it is corrected, without it the same is done once more. */
  old?: NewChange & { id?: string };
  close: () => void;
  done: () => void;
}) {
  const fields = all.fields.filter(({ key }) => key !== 'name');
  const [act, set] = useState<Act>(old?.act ?? given ?? { does: 'field', field: (fields.find(({ key }) => key === 'special_hours') ?? fields[0])?.key ?? '', value: null, mode: 'keep' });
  const [where, at] = useState(old?.where ?? first);
  const [title, name] = useState(old?.id ? old.title : '');
  const [from, begin] = useState(old?.id ? old.from ?? '' : '');
  const [until, end] = useState(old?.id ? old.until ?? '' : '');
  const [trying, tryFirst] = useState(!!old?.id && !!old.few);
  const [few, pick] = useState<string[]>(old?.id ? old.few ?? [] : []);
  /** Names in braces that no location has are meant to be read like that. */
  const [asItIs, mean] = useState(false);
  const below = useRef<HTMLDivElement>(null);
  const [names, learn] = useState<Names>(NO_NAMES);
  const [seen, look] = useState<Look>();
  const [shown, show] = useState('');
  const [turn, again] = useState(0);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const more = useLoaded(async (signal) => {
    const [offers, places] = await Promise.all([
      read<Offers>(siteId, '/services', signal), read<{ places: Place[] }>(siteId, '/added', signal),
    ]);
    return { entries: offers.entries.filter(({ owner, kind }) => !owner && kind === 'services'), places: places.places };
  }, [siteId]);
  const field = act.does === 'field' ? fields.find(({ key }) => key === act.field) : undefined;
  const [start] = useState(() => JSON.stringify([act, where, title, from, until, trying, few]));
  const { mayClose, done: saved } = useUnsaved(JSON.stringify([act, where, title, from, until, trying, few]) !== start);
  const change = (next: Act) => { look(undefined); mean(false); errors.clear(); set(next); };
  const form = useMemo<FormContext>(() => ({
    siteId, names, readOnly: false, problem: () => undefined,
    learn: ({ refs, media }) => learn((old) => ({
      refs: new Map([...old.refs, ...(refs ?? []).map((ref) => [ref.id, ref] as const)]),
      media: new Map([...old.media, ...(media ?? []).map((file) => [file.id, file] as const)]),
    })),
  }), [siteId, names]);
  const said = title.trim() || named(act, fields, act.does === 'price' ? more.value?.entries.find(({ id }) => id === act.entry)?.title : '');
  const bodyOf = (act: Act): NewChange => ({ title: said, act, where, few: trying ? few : null, from: from || null, until: until || null, ...(asItIs && { as_it_is: true }) });
  const ready = isSaid(where) && (!trying || few.length > 0) && (act.does !== 'section' || !!act.section.at) && (act.does !== 'price' || !!act.entry);
  const run = async (action: () => Promise<void>) => {
    wait(true);
    errors.clear();
    try {
      await action();
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  };
  const check = async (act: Act) => {
    const found = await send<Look>(siteId, 'POST', '/changes/check', bodyOf(act));
    look(found);
    show((old) => (found.show.some(({ id }) => id === old) ? old : found.show[0]?.id ?? ''));
    again((n) => n + 1);
  };
  // What was found stands below a long form.
  useEffect(() => { if (seen) below.current?.scrollIntoView?.({ block: 'start', behavior: 'smooth' }); }, [turn]);
  const isFirst = useRef(true);
  useEffect(() => { if (isFirst.current) isFirst.current = false; else look(undefined); }, [where, trying, few]);
  const mode = 'mode' in act ? act.mode : 'keep';
  const count = seen ? (trying ? Math.min(few.length, seen.of) : seen.of) : 0;
  const keepsAll = !!seen?.own_count && 'mode' in act && mode === 'keep';
  const several = field?.type === 'repeater';
  const modes: [Mode, string][] = [
    ['keep', t('locations.ChangeForm.keep')], ['replace', t('locations.ChangeForm.replace')],
    ...(several ? [['add', t('locations.ChangeForm.add')] as [Mode, string]] : []),
  ];
  return (
    <Dialog title={old?.id ? old.title : t('locations.HeadOffice.change')} class="loc-change" onDismiss={() => !busy && mayClose() && close()}>
      <form class="stack collections" onSubmit={(event) => {
        event.preventDefault();
        void run(async () => {
          if (!seen) return check(act);
          if (await live<{ change: Change }>(siteId, old?.id ? 'PUT' : 'POST', '/changes' + (old?.id ? '/' + encodeURIComponent(old.id) : ''), bodyOf(act))) {
            saved();
            done();
          }
        });
      }}>
        {!given && act.does !== 'same' && (
          <Field label={t('locations.ChangeForm.what')}>
            {(props) => (
              <Select {...props} value={act.does === 'field' ? 'field:' + act.field : act.does} onChange={(event) => {
                const to = event.currentTarget.value;
                if (to.startsWith('field:')) change({ does: 'field', field: to.slice(6), value: null, mode: 'keep' });
                else if (to === 'price') change({ does: 'price', entry: more.value?.entries[0]?.id ?? '', price: '', mode: 'keep' });
                else change({ does: 'section', section: { id: newItemId(), kind: 'notice', at: more.value?.places[0]?.id } });
              }}>
                <optgroup label={t('locations.ChangeForm.facts')}>
                  {fields.map(({ key, name: label }) => <option key={key} value={'field:' + key}>{label}</option>)}
                </optgroup>
                <optgroup label={t('locations.ChangeForm.page')}>
                  {!!more.value?.places.length && <option value="section">{t('locations.ChangeForm.section')}</option>}
                  {!!more.value?.entries.length && <option value="price">{t('locations.ChangeForm.price')}</option>}
                </optgroup>
              </Select>
            )}
          </Field>
        )}
        {act.does === 'field' && field && <FieldControl field={{ ...field, required: false, help: '' }} path="value" value={act.value ?? undefined} form={form} onChange={(value) => change({ ...act, value: value ?? null })} />}
        {act.does === 'price' && (
          <div class="loc-row">
            <Select aria-label={t('locations.ChangeForm.service')} value={act.entry} onChange={(event) => change({ ...act, entry: event.currentTarget.value })}>
              {more.value?.entries.map(({ id, title: label, price }) => <option key={id} value={id}>{label} {price && `(${price})`}</option>)}
            </Select>
            <Input required maxLength={60} aria-label={t('locations.ChangeForm.new_price')} placeholder={t('locations.ChangeForm.new_price')} value={act.price} onInput={(event) => change({ ...act, price: event.currentTarget.value })} />
          </div>
        )}
        {act.does === 'section' && (
          <>
            {(more.value?.places.length ?? 0) > 1 && (
              <Field label={t('locations.ChangeForm.place')}>
                {(props) => (
                  <Select {...props} value={act.section.at} onChange={(event) => change({ ...act, section: { ...act.section, at: event.currentTarget.value } })}>
                    {more.value!.places.map((place) => <option key={place.id} value={place.id}>{place.name || t('locations.Parts.place')}</option>)}
                  </Select>
                )}
              </Field>
            )}
            <SectionForm section={act.section} change={(section) => change({ ...act, section })} />
          </>
        )}
        {act.does === 'same' && <p>{t('locations.ChangeForm.same_help')}</p>}
        <Where value={where} onChange={at} groups={all.groups} rows={all.rows} label={t('locations.ChangeForm.where')} />
        <details class="loc-more">
          <summary>{t('locations.ChangeForm.more')}</summary>
          <Field label={t('locations.ChangeForm.name')}>{(props) => <Input {...props} maxLength={200} placeholder={said} value={title} onInput={(event) => name(event.currentTarget.value)} />}</Field>
          <div class="loc-row">
            <Field label={t('locations.ChangeForm.from')} help={t('locations.ChangeForm.clock')}>{(props) => <Input {...props} type="datetime-local" value={from} onInput={(event) => { begin(event.currentTarget.value); look(undefined); }} />}</Field>
            <Field label={t('locations.ChangeForm.until')} help={t('locations.ChangeForm.until_help')}>{(props) => <Input {...props} type="datetime-local" value={until} onInput={(event) => { end(event.currentTarget.value); look(undefined); }} />}</Field>
          </div>
          <label class="check"><input type="checkbox" checked={trying} onChange={(event) => tryFirst(event.currentTarget.checked)} /> {t('locations.ChangeForm.few')}</label>
          {trying && <Places rows={all.rows} value={few} onChange={pick} label={t('locations.ChangeForm.few_which')} />}
        </details>
        {seen && (
          <div class="loc-look" role="status" ref={below}>
            <strong>{seen.of ? t('locations.ChangeForm.reaches', { count }) : t('locations.ChangeForm.nobody')}</strong>
            {!seen.of && <p>{keepsAll ? t('locations.ChangeForm.nobody_keeps') : t('locations.ChangeForm.nobody_same')}</p>}
            {seen.of > 0 && <p>{seen.names.slice(0, 8).join(', ')}{seen.of > 8 && ' ' + t('locations.model.more', { count: seen.of - 8 })}</p>}
            {seen.nowhere && <p class="loc-warn">{t('locations.ChangeForm.nowhere', { field: field?.name ?? '' })}</p>}
            {seen.unknown?.map(({ name: word, near }) => <p class="loc-warn" key={word}>{near ? t('locations.ChangeForm.unknown_near', { name: `{${word}}`, near: `{${near}}` }) : t('locations.ChangeForm.unknown', { name: `{${word}}` })}</p>)}
            {!!seen.unknown?.length && <label class="check"><input type="checkbox" checked={asItIs} onChange={(event) => mean(event.currentTarget.checked)} /> {t('locations.ChangeForm.as_it_is')}</label>}
            {seen.lacks?.map(({ name: word, count: many, names: who }) => <p class="loc-warn" key={word}>{t('locations.ChangeForm.lacks', { count: many, name: `{${word}}`, names: who.slice(0, 5).join(', ') + (many > 5 ? ' …' : '') })}</p>)}
            {seen.page && <p>{seen.page.changes ? t('locations.ChangeForm.page_too', { path: seen.page.path }) : t('locations.ChangeForm.page_not', { path: seen.page.path, price: seen.page.price })}</p>}
            {seen.own_count > 0 && 'mode' in act && (
              <fieldset class="loc-modes">
                <legend>{t('locations.ChangeForm.own', { count: seen.own_count })}</legend>
                {modes.map(([id, label]) => (
                  <label class="check" key={id}><input type="radio" name="mode" checked={mode === id} onChange={() => { const next = { ...act, mode: id } as Act; set(next); void run(() => check(next)); }} /> {label}</label>
                ))}
                {seen.own.slice(0, 5).map((one) => <small key={one.id}>{one.name}: {act.does === 'price' ? String(one.value) : textOf(field, one.value)}</small>)}
              </fieldset>
            )}
            {seen.show.length > 0 && (
              <>
                <div class="view-toggle" role="group" aria-label={t('locations.ChangeForm.shown')}>
                  {seen.show.map(({ id, name: label }) => <button type="button" key={id} aria-pressed={shown === id} onClick={() => show(id)}>{label}</button>)}
                </div>
                <iframe key={shown + turn} sandbox="" class="loc-shown" title={seen.show.find(({ id }) => id === shown)?.name} src={`/api/editor/sites/${encodeURIComponent(siteId)}/locations/changes/look/${encodeURIComponent(shown)}#gesso-changed`} />
              </>
            )}
          </div>
        )}
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={() => mayClose() && close()}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !ready || (!!seen && (!seen.of || (!!seen.unknown?.length && !asItIs)))}>
            {!seen ? t('locations.ChangeForm.look') : from ? t('locations.ChangeForm.plan') : t('locations.ChangeForm.publish', { count })}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
