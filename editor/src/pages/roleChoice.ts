/** Roles that a site makes for itself, for every screen that gives one. */
import { INVITE_ROLES } from '../auth/roles';
import { messageFrom, send } from '../auth/send';
import { t } from '../words';

export type Place =
  | { kind: 'folder'; at: string }
  | { kind: 'page'; id: string }
  | { kind: 'collection'; id: string }
  | { kind: 'item'; collection: string; id: string };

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
  builtIn: { role: string; holds: string[]; mayGive: boolean; mayGiveDesign: boolean }[];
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
