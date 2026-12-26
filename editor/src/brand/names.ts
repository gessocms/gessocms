import type { Audience, Group, Standing } from './api';
import { isAll } from './api';
import { ALL, inWords, type Row, type Where } from '../locations/model';
import { t } from '../words';

const KINDS: Record<string, string> = {
  page: t('brand.names.page'), part: 'Shared part', layout: t('brand.names.layout'), type: 'Content type', entry: t('brand.names.entry'), form: t('brand.names.form'), look: t('brand.names.look_and_menu'), values: t('brand.names.values'),
};
export const kindOf = (kind: string) => KINDS[kind] ?? kind;
/** The look has no name of its own. */
export const titleOf = (one: { title: string; kind: string }) => (one.kind === 'look' || one.kind === 'values' ? kindOf(one.kind) : one.title || '…');

const STANDINGS: Record<Standing, string> = {
  none: t('brand.names.not_connected'), silent: t('brand.names.not_reachable'), trouble: t('brand.names.needs_a_look'), waits: t('brand.names.waits_for_a_click_there'), behind: t('brand.names.on_its_way'), live: t('brand.names.up_to_date'),
};
export const standingOf = (standing: Standing) => STANDINGS[standing];

type One = { id: string; name: string; groups: string[] };

/** The same question and words as for locations with a page here. */
export const whereOf = (rule: Audience): Where => (isAll(rule) ? ALL : { how: rule.only ? 'only' : 'except', groups: rule.groups, places: rule.locations });
export const groupsOf = (groups: Group[], locations: { groups: string[] }[]) => groups.map(({ id, name }) => ({ id, name, count: locations.filter((one) => one.groups.includes(name) || one.groups.includes(id)).length }));
/** Without the groups of those who are not meant with them. */
export const rowsOf = (locations: One[], groups: Group[], but: string[] = []): Row[] => locations.map((one) => ({
  id: one.id, name: one.name, address: '', town: '', path: null, state: 'live', own: 0, added: 0, pages: 0,
  groups: but.includes(one.id) ? [] : groups.filter(({ id, name }) => one.groups.includes(name) || one.groups.includes(id)).map(({ id }) => id),
}));

/** A rule in a few words. */
export function ruleOf(rule: Audience, locations: One[], groups: Group[]): string {
  const said = inWords(whereOf(rule), groupsOf(groups, []), locations);
  const but = locations.filter(({ id }) => rule.groups?.length && rule.but?.includes(id)).map(({ name }) => name);
  return but.length ? t('brand.names.without', { said, names: but.slice(0, 3).join(', ') + (but.length > 3 ? ' …' : '') }) : said;
}

/** `{city}`, as it stands in a text. */
export const inBraces = (keys: string[]) => keys.map((key) => `{${key}}`).join(', ');
