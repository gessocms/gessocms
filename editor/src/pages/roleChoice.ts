/** Roles that a site makes for itself, for every screen that gives one. */
import { useEffect, useState } from 'preact/hooks';
import { INVITE_ROLES } from '../auth/roles';
import { messageFrom, send } from '../auth/send';
import { t } from '../words';

export type Place =
  | { kind: 'folder'; at: string }
  | { kind: 'page'; id: string }
  | { kind: 'collection'; id: string }
  | { kind: 'item'; collection: string; id: string };

export const keyOf = (place: Place) => JSON.stringify([place.kind, 'at' in place ? place.at : place.id]);

export function called(place: Place, name: string | null | undefined): string {
  if (place.kind === 'folder') return place.at ? t('pages.OwnRoles.below', { at: '/' + place.at }) : t('pages.OwnRoles.every_page');
  if (name === undefined) return '…';
  const it = name ?? t('pages.OwnRoles.gone');
  if (place.kind === 'collection') return t('pages.OwnRoles.every_item', { name: it });
  return place.kind === 'page' ? t('pages.OwnRoles.one_page', { name: it }) : t('pages.OwnRoles.one_item', { name: it });
}

type Names = Record<string, string | null>;
/** What the pages, items and collections among them are called. Asked for once each. */
export function usePlaceNames(places: Place[]): [Names, (add: (now: Names) => Names) => void] {
  const [names, setNames] = useState<Names>({});
  const unknown = [...new Map(places.filter((place) => place.kind !== 'folder' && !(keyOf(place) in names)).map((place) => [keyOf(place), place])).values()];
  const wanted = JSON.stringify(unknown);
  useEffect(() => {
    if (!unknown.length) return;
    void send('/roles/places', 'POST', '', { places: unknown }).then(({ names: found }) => {
      if (Array.isArray(found)) setNames((now) => ({ ...now, ...Object.fromEntries(unknown.map((place, n) => [keyOf(place), found[n] ?? null])) }));
    }, () => {});
  }, [wanted]);
  return [names, setNames];
}

/** The parts of the site in one line. Empty until all that it says is known. */
export function whereOf(places: Place[], names: Names): string {
  const first = places.slice(0, 3);
  if (first.some((place) => place.kind !== 'folder' && !(keyOf(place) in names))) return '';
  const all = first.map((place) => called(place, names[keyOf(place)])).join(', ');
  return places.length > 3 ? t('pages.roleChoice.and_more', { all, count: places.length - 3 }) : all;
}

export interface OwnRole {
  id: string;
  name: string;
  holds: string[];
  /** The whole site, the places of the role, or places that each person has. */
  reach: 'everywhere' | 'places' | 'person';
  places: Place[];
  people: number;
  mayGive: boolean;
}
export interface Permitted { name: string; needs: string[]; wholeSite: boolean }
export interface Roles {
  roles: OwnRole[];
  builtIn: { role: string; holds: string[]; mayGive: boolean; mayGiveDesign: boolean; mayGiveMessages?: boolean }[];
  permissions: Permitted[];
}

/** What is sent to give somebody a role. */
export interface Gives { role: string; roleId?: string; places?: Place[] }

export const loadRoles = async (): Promise<Roles> => {
  const data = await send('/roles', 'GET', t('pages.roleChoice.not_loaded'));
  const list = (name: string) => (Array.isArray(data[name]) ? data[name] : []) as never[];
  return { roles: list('roles'), builtIn: list('builtIn'), permissions: list('permissions') };
};

type Module = typeof import('./OwnRoles');
export const loadOwnRoles = (): Promise<Module> => {
  const url = './ownRoles.js';
  return import.meta.env.DEV ? import('./OwnRoles') : import(/* @vite-ignore */ url);
};

/** The role that a choice of [`choices`] stands for. */
export const givesOf = (value: string, all?: Roles): Gives =>
  all?.roles.some(({ id }) => id === value) ? { role: 'custom', roleId: value } : { role: value };

/** Whether the places of this role are chosen for each person. */
export const asksWhere = (value: string, all?: Roles) => all?.roles.find(({ id }) => id === value)?.reach === 'person';

export interface Choice { value: string; label: string; detail: string }

/** Every role that whoever looks may give, those of the site last. `with`: one that is there already. */
export function choices(all: Roles | undefined, options: { owner?: boolean; with?: string } = {}): Choice[] {
  const may = (value: string, mayGive = true) => mayGive || value === options.with;
  const of = (role: string) => all?.builtIn.find((one) => one.role === role)?.mayGive;
  const usual = INVITE_ROLES.filter(({ role }) => may(role, of(role))).map(({ role, label, detail }) => ({ value: role, label, detail }));
  const owner = options.owner && may('owner', of('owner')) ? [{ value: 'owner', label: t('auth.roles.owner'), detail: '' }] : [];
  const own = (all?.roles ?? []).filter(({ id, mayGive }) => may(id, mayGive)).map(({ id, name, reach }) => ({
    value: id, label: name, detail: reach === 'everywhere' ? t('pages.roleChoice.everywhere') : t('pages.roleChoice.a_part'),
  }));
  return [...usual, ...owner, ...own];
}

export const failed = (cause: unknown) => messageFrom(cause, t('pages.roleChoice.failed'));
