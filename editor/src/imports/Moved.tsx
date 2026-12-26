import { Button, Select } from '../ui/controls';
import type { Answer, Decision, Plan } from './api';
import { count } from './logic';
import { Check, Fold, More } from './parts';
import { t } from '../words';

/** Colors, fonts and sizes of the old site as names of this one. */
export function OldLook({ look, on, change }: { look: Plan['look']; on: boolean; change: (on: boolean) => void }) {
  if (!look.colours.length && !look.fonts.length && !look.sizes) return null;
  if (!look.can) {
    return <p>{look.reason === 'approval' ? t('imports.Moved.look_needs_approval') : t('imports.Moved.look_not_allowed')}</p>;
  }
  return <div class="import-look">
    <Check on={on} change={change}>{t('imports.Moved.take_over_the_look')}</Check>
    {look.colours.length > 0 && <ul aria-label={t('imports.Moved.colors_of_the_old_site')}>
      {look.colours.slice(0, 16).map((color, i) => <li key={i} title={color} style={{ background: color }}><span class="sr-only">{color}</span></li>)}
    </ul>}
    {look.fonts.length > 0 && <small>{t('imports.Moved.fonts', { fonts: look.fonts.join(', ') })}</small>}
  </div>;
}

export function Forms({ forms, on, change }: { forms: Plan['forms']; on: boolean; change: (on: boolean) => void }) {
  if (!forms.total) return null;
  return <section class="settings-section">
    <h2>{t('imports.Moved.forms')}</h2>
    {forms.reason ? <p>{forms.reason}</p>
      : <Check on={on} change={change}>{t('imports.Moved.make_the_forms', { forms: count(forms.total, t('imports.Moved.form'), t('imports.Moved.forms_2')) })}</Check>}
    <Fold title={t('imports.Review.which_ones')}>
      <ul class="import-list">{forms.list.map((form, i) => <li key={i}>
        <span>{form.title}</span>
        <small>{count(form.fields, t('imports.Moved.question'), t('imports.Moved.questions'))} · {form.uses ? count(form.uses, t('imports.Moved.place'), t('imports.Moved.places')) : t('imports.Moved.on_no_page')}</small>
      </li>)}</ul>
      <More total={forms.total} shown={forms.list.length} />
    </Fold>
  </section>;
}

const TITLES: Record<Decision['kind'], (what: string) => string> = {
  service: (what) => t('imports.Moved.service', { what }),
  price: (what) => t('imports.Moved.price', { what }),
  text: (what) => t('imports.Moved.text', { what }),
  section: (what) => t('imports.Moved.section', { what }),
  page: (what) => t('imports.Moved.page', { what }),
};

function One({ of: one, change }: { of: Decision; change: (answer: Answer) => void }) {
  return <li>
    <label>
      <span><b>{one.place_name}</b>
        {one.own && <small>{one.own}</small>}
        {one.common && <small class="import-common">{t('imports.Moved.the_others', { text: one.common })}</small>}
      </span>
      <Select value={one.answer} onChange={(event) => change(event.currentTarget.value as Answer)}>
        <option value="own">{t('imports.Moved.keep_its_own')}</option>
        <option value="common">{t('imports.Moved.like_the_others')}</option>
      </Select>
    </label>
  </li>;
}

/** A network or many websites of one brand become one website. */
export function Locations({ of }: { of: Plan['locations'] }) {
  if (!of) return null;
  return <section class="settings-section">
    <h2>{t('imports.Moved.locations')}</h2>
    <p>{t('imports.Moved.become_locations', { locations: count(of.count, t('imports.Moved.location'), t('imports.Moved.locations_2')) })}{!of.on && ` ${t('imports.Moved.turns_on_the_add_on')}`}</p>
  </section>;
}

/** What one location says differently. What all of them say is shared already. */
export function Decisions({ of: { total, list }, change }: { of: Plan['decisions']; change: (answers: Record<string, Answer>) => void }) {
  if (!total) return null;
  const groups = new Map<string, Decision[]>();
  for (const one of list) {
    const key = one.kind + ' ' + one.what;
    groups.set(key, [...(groups.get(key) ?? []), one]);
  }
  const all = (some: Decision[], answer: Answer) => Object.fromEntries(some.map((one) => [one.id, answer]));
  const Both = ({ of: some, about }: { of: Decision[]; about?: string }) => <div class="import-both" role="group" aria-label={about ?? t('imports.Moved.all_of_them')}>
    <Button disabled={some.every((one) => one.answer === 'own')} onClick={() => change(all(some, 'own'))}>{t('imports.Moved.keep_all')}</Button>
    <Button disabled={some.every((one) => one.answer === 'common')} onClick={() => change(all(some, 'common'))}>{t('imports.Moved.all_like_the_others')}</Button>
  </div>;
  return <section class="settings-section">
    <h2>{t('imports.Moved.what_is_different')}</h2>
    <p>{t('imports.Moved.everything_else_is_shared', { total: count(total, t('imports.Moved.thing_is'), t('imports.Moved.things_are')) })}</p>
    {list.length > 1 && <Both of={list} />}
    {[...groups].map(([key, some]) => {
      const title = TITLES[some[0]!.kind](some[0]!.what);
      return <Fold key={key} title={some.length > 1 ? `${title} (${some.length.toLocaleString()})` : title} open={groups.size <= 6}>
        {some.length > 2 && <Both of={some} about={title} />}
        <ul class="import-people import-decisions">{some.map((one) => <One key={one.id} of={one} change={(answer) => change({ [one.id]: answer })} />)}</ul>
      </Fold>;
    })}
    <More total={total} shown={list.length} />
  </section>;
}
