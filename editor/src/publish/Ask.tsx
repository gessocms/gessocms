import type { FieldErrors } from '../ui/fieldErrors';
import { Input } from '../ui/controls';
import { dayOf } from '../ui/time';
import './ask.css';
import { t } from '../words';

export interface Person {
  id: string;
  name: string;
}

/** Who should look at it, and the day it is needed by. Nobody means everybody who may approve. */
export interface Asked {
  reviewers: string[];
  due: string;
}
export const NOBODY: Asked = { reviewers: [], due: '' };

/** `2027-03-20` as people read it. */
export const plainDay = (day: string): string => dayOf(Date.parse(day) / 864e5);

/** Whom to ask, and by when. Closed until somebody wants it. */
export function Ask({ people, value, set, disabled, errors }: {
  people: Person[];
  value: Asked;
  set: (next: Asked) => void;
  disabled: boolean;
  errors: Pick<FieldErrors, 'at' | 'note'>;
}) {
  return (
    <details class="ask-who">
      <summary>{t('publish.Ask.choose_who_looks_at_it')}</summary>
      {people.length > 0 && (
        <fieldset disabled={disabled}>
          <legend>{t('publish.Ask.reviewers')}</legend>
          {people.map(({ id, name }) => (
            <label key={id}>
              <input type="checkbox" checked={value.reviewers.includes(id)} onChange={(event) =>
                set({ ...value, reviewers: event.currentTarget.checked ? [...value.reviewers, id] : value.reviewers.filter((one) => one !== id) })} />
              <bdi>{name}</bdi>
            </label>
          ))}
          <small>{t('publish.Ask.without_a_choice_everybody_who')}</small>
        </fieldset>
      )}
      <label class="ask-due">{t('publish.Ask.needed_by')}
        <Input type="date" value={value.due} disabled={disabled} onInput={(event) => set({ ...value, due: event.currentTarget.value })} {...errors.at('due_on')} />
      </label>
      {errors.note('due_on')}
    </details>
  );
}

/** Who was asked, in one line. */
export function AskedLine({ asked = [], due }: { asked?: Person[]; due?: string | null }) {
  if (!asked.length && !due) return null;
  const names = new Intl.ListFormat('en').format(asked.map(({ name }) => name));
  return <p class="asked-line">{names && <>{t('publish.Ask.asked')} <bdi>{names}</bdi></>}{names && due && ' · '}{due && <>{t('publish.Ask.needed_by_2', { due: plainDay(due) })}</>}</p>;
}
