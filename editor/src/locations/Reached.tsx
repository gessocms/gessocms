import type { ComponentChildren } from 'preact';
import type { Field } from '../collections/model';
import { t } from '../words';
import type { Act, Look, Mode } from './model';
import { textOf } from './say';
import './reached.css';

const few = (names: string[], most: number, of: number) => names.slice(0, most).join(', ') + (of > most ? ' ' + t('locations.model.more', { count: of - most }) : '');

/** How many locations a change reaches and what to know about them. Whoever makes it and whoever approves it read the same. */
export function Reached({ seen, act, field, count = seen.of, children }: { seen: Look; act: Act; field?: Field; count?: number; children?: ComponentChildren }) {
  const keepsAll = seen.own_count > 0 && 'mode' in act && act.mode === 'keep';
  return (
    <>
      <strong>{seen.of ? t('locations.ChangeForm.reaches', { count }) : t('locations.ChangeForm.nobody')}</strong>
      {!seen.of && <p>{keepsAll ? t('locations.ChangeForm.nobody_keeps') : t('locations.ChangeForm.nobody_same')}</p>}
      {seen.of > 0 && <p>{few(seen.names, 8, seen.of)}</p>}
      {seen.nowhere && <p class="loc-warn">{t('locations.ChangeForm.nowhere', { field: field?.name ?? '' })}</p>}
      {seen.unknown?.map(({ name: word, near }) => <p class="loc-warn" key={word}>{near ? t('locations.ChangeForm.unknown_near', { name: `{${word}}`, near: `{${near}}` }) : t('locations.ChangeForm.unknown', { name: `{${word}}` })}</p>)}
      {children}
      {seen.lacks?.map(({ name: word, count: many, names: who }) => <p class="loc-warn" key={word}>{t('locations.ChangeForm.lacks', { count: many, name: `{${word}}`, names: who.slice(0, 5).join(', ') + (many > 5 ? ' …' : '') })}</p>)}
      {seen.page && <p>{seen.page.changes ? t('locations.ChangeForm.page_too', { path: seen.page.path }) : t('locations.ChangeForm.page_not', { path: seen.page.path, price: seen.page.price })}</p>}
    </>
  );
}

/** What becomes of what locations wrote themselves. */
export const MODES: Record<Mode, string> = {
  keep: t('locations.ChangeForm.keep'), replace: t('locations.ChangeForm.replace'), add: t('locations.ChangeForm.add'),
};

/** The first of what locations have of their own in the same place. */
export function Own({ seen, act, field }: { seen: Look; act: Act; field?: Field }) {
  return <>{seen.own.slice(0, 5).map((one) => <small key={one.id}>{one.name}: {act.does === 'field' ? textOf(field, one.value) : String(one.value ?? '')}</small>)}</>;
}
