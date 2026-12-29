import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { FieldControl, type FormContext } from '../collections/FieldControl';
import { newItemId } from '../collections/ids';
import { NO_NAMES, type Names } from '../collections/model';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Field } from '../ui/kit';
import { useLoaded } from '../ui/loaded';
import { Frames } from '../ui/Frames';
import { useUnsaved } from '../ui/unsaved';
import { can } from '../state/role';
import { t } from '../words';
import { ALL, live, read, send, type Act, type Change, type Look, type Mode, type NewChange, type Offers, type Overview, type Place, type Where as At } from './model';
import { MODES, Own, Reached } from './Reached';
import { named } from './say';
import { SectionForm } from './SectionForm';
import { isSaid, Places, Where } from './Where';

/** One change for as many locations as somebody chooses: what, where, when, a look at what happens, and out. */
export function ChangeForm({ siteId, all, where: first = ALL, act: given, old, corrects, close, done }: {
  siteId: string;
  all: Overview;
  where?: At;
  /** What to change, when that is known already. */
  act?: Act;
  /** One that is there already: with its id it is corrected, without it the same is done once more. */
  old?: NewChange & { id?: string };
  /** The request that came back and that this one stands for. It has all of what was sent. */
  corrects?: string;
  close: () => void;
  done: () => void;
}) {
  const fields = all.fields.filter(({ key }) => key !== 'name');
  const [act, set] = useState<Act>(old?.act ?? given ?? { does: 'field', field: (fields.find(({ key }) => key === 'special_hours') ?? fields[0])?.key ?? '', value: null, mode: 'keep' });
  const [where, at] = useState(old?.where ?? first);
  const whole = !!(old?.id || (old && corrects));
  const [title, name] = useState(whole ? old!.title : '');
  const [from, begin] = useState(whole ? old!.from ?? '' : '');
  const [until, end] = useState(whole ? old!.until ?? '' : '');
  const [trying, tryFirst] = useState(whole && !!old!.few);
  const [few, pick] = useState<string[]>(whole ? old!.few ?? [] : []);
  /** Names in braces that no location has are meant to be read like that. */
  const [asItIs, mean] = useState(whole && !!old!.as_it_is);
  const below = useRef<HTMLDivElement>(null);
  const [names, learn] = useState<Names>(NO_NAMES);
  const [seen, look] = useState<Look>();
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
  const nameOf = (act: Act) => named(act, fields, act.does === 'price' ? more.value?.entries.find(({ id }) => id === act.entry)?.title : '');
  // Nobody wrote a name that only says what the change says, so it changes along.
  const own = old && title === nameOf(old.act) ? '' : title;
  const said = own.trim() || nameOf(act);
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
    again((n) => n + 1);
  };
  // What was found stands below a long form.
  useEffect(() => { if (seen) below.current?.scrollIntoView?.({ block: 'start', behavior: 'smooth' }); }, [turn]);
  const isFirst = useRef(true);
  useEffect(() => { if (isFirst.current) isFirst.current = false; else look(undefined); }, [where, trying, few]);
  const mode = 'mode' in act ? act.mode : 'keep';
  const count = seen ? (trying ? Math.min(few.length, seen.of) : seen.of) : 0;
  const several = field?.type === 'repeater';
  const modes: Mode[] = ['keep', 'replace', ...(several ? ['add' as const] : [])];
  return (
    <Dialog title={old?.id ? old.title : t('locations.HeadOffice.change')} class="loc-change" onDismiss={() => !busy && mayClose() && close()}>
      <form class="stack collections" onSubmit={(event) => {
        event.preventDefault();
        void run(async () => {
          if (!seen) return check(act);
          if (await live<{ change: Change }>(siteId, old?.id ? 'PUT' : 'POST', '/changes' + (old?.id ? '/' + encodeURIComponent(old.id) : ''), bodyOf(act), { corrects, sent: () => { saved(); done(); } })) {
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
          <Field label={t('locations.ChangeForm.name')}>{(props) => <Input {...props} maxLength={200} placeholder={said} value={own} onInput={(event) => name(event.currentTarget.value)} />}</Field>
          <div class="loc-row">
            <Field label={t('locations.ChangeForm.from')} help={t('locations.ChangeForm.clock')}>{(props) => <Input {...props} type="datetime-local" value={from} onInput={(event) => { begin(event.currentTarget.value); look(undefined); }} />}</Field>
            <Field label={t('locations.ChangeForm.until')} help={t('locations.ChangeForm.until_help')}>{(props) => <Input {...props} type="datetime-local" value={until} onInput={(event) => { end(event.currentTarget.value); look(undefined); }} />}</Field>
          </div>
          <label class="check"><input type="checkbox" checked={trying} onChange={(event) => tryFirst(event.currentTarget.checked)} /> {t('locations.ChangeForm.few')}</label>
          {trying && <Places rows={all.rows} value={few} onChange={pick} label={t('locations.ChangeForm.few_which')} />}
        </details>
        {seen && (
          <div class="loc-look" role="status" ref={below}>
            <Reached seen={seen} act={act} field={field} count={count}>
              {!!seen.unknown?.length && <label class="check"><input type="checkbox" checked={asItIs} onChange={(event) => mean(event.currentTarget.checked)} /> {t('locations.ChangeForm.as_it_is')}</label>}
            </Reached>
            {seen.own_count > 0 && 'mode' in act && (
              <fieldset class="loc-modes">
                <legend>{t('locations.ChangeForm.own', { count: seen.own_count })}</legend>
                {modes.map((id) => (
                  <label class="check" key={id}><input type="radio" name="mode" checked={mode === id} onChange={() => { const next = { ...act, mode: id } as Act; set(next); void run(() => check(next)); }} /> {MODES[id]}</label>
                ))}
                <Own seen={seen} act={act} field={field} />
              </fieldset>
            )}
            <Frames turn={turn} label={t('locations.ChangeForm.shown')} frames={seen.show.map(({ id, name }) => ({ name, src: `/api/editor/sites/${encodeURIComponent(siteId)}/locations/changes/look/${encodeURIComponent(id)}` }))} />
          </div>
        )}
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={() => mayClose() && close()}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !ready || (!!seen && (!seen.of || (!!seen.unknown?.length && !asItIs)))}>
            {!seen ? t('locations.ChangeForm.look') : seen.review || !can('publish') ? t('pages.ApprovalDialog.send_for_review') : from ? t('locations.ChangeForm.plan') : t('locations.ChangeForm.publish', { count })}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
