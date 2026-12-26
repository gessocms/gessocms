import type { Audience, Group, Standing } from './api';
import { isAll } from './api';
import { t } from '../words';

const KINDS: Record<string, string> = {
  page: t('locations.names.page'), part: 'Shared part', layout: t('locations.names.layout'), type: 'Content type', entry: t('locations.names.entry'), form: t('locations.names.form'), look: t('locations.names.look_and_menu'), values: t('locations.names.values'),
};
export const kindOf = (kind: string) => KINDS[kind] ?? kind;
/** The look has no name of its own. */
export const titleOf = (one: { title: string; kind: string }) => (one.kind === 'look' || one.kind === 'values' ? kindOf(one.kind) : one.title || '…');

const STANDINGS: Record<Standing, string> = {
  none: t('locations.names.not_connected'), silent: t('locations.names.not_reachable'), trouble: t('locations.names.needs_a_look'), waits: t('locations.names.waits_for_a_click_there'), behind: t('locations.names.on_its_way'), live: t('locations.names.up_to_date'),
};
export const standingOf = (standing: Standing) => STANDINGS[standing];

/** A rule in a few words. */
export function ruleOf(rule: Audience, locations: { id: string; name: string }[], groups: Group[]): string {
  if (isAll(rule)) return t('locations.names.all_locations');
  const called = [
    ...groups.filter(({ id }) => rule.groups?.includes(id)).map(({ name }) => name),
    ...locations.filter(({ id }) => rule.locations?.includes(id)).map(({ name }) => name),
  ];
  const names = called.length > 3 ? t('locations.names.and_more', { names: called.slice(0, 2).join(', '), count: called.length - 2 }) : called.join(', ');
  if (!called.length) return rule.only ? t('locations.names.nowhere') : t('locations.names.all_locations');
  return rule.only ? t('locations.names.only', { names }) : t('locations.names.all_except', { names });
}

/** `{city}`, as it stands in a text. */
export const inBraces = (keys: string[]) => keys.map((key) => `{${key}}`).join(', ');
