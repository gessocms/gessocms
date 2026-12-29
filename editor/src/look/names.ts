import type { StateName } from '../state/types';

/** The names for the look of a site, and the text and button styles made of them. */
export interface Named {
  id: string;
  name: string;
  /** What it stands for now, such as `#eeddcc` or `24px`. */
  value: string;
  /** In dark mode, when it is another one there. */
  dark?: string;
  /** What people read in place of `value`: pixels for a size of text that is stored in rem. */
  shown?: string;
  /** What a style is set to. */
  css: string;
  builtIn: boolean;
  changed: boolean;
}
export interface LookStyle {
  id: string;
  name: string;
  style: Record<string, string>;
  builtIn: boolean;
  changed: boolean;
}
/** Text and what is behind it that are hard to tell apart. */
export interface Weak {
  group: 'colors' | Family;
  /** Only in dark mode. */
  dark?: boolean;
  id: string;
  name: string;
  state: '' | StateName;
  behind: string;
  text: string;
  background: string;
  ratio: number;
  needed: number;
}
export const GROUPS = ['colors', 'type', 'space', 'radius', 'shadow', 'width', 'font', 'weight', 'line', 'gradient'] as const;
export type Group = (typeof GROUPS)[number];
/** `classes` are the block styles. Every kind of block can wear them, and several at once. */
export const FAMILIES = ['text', 'buttons', 'classes'] as const;
export type Family = (typeof FAMILIES)[number];

export type OwnName = { id: string; name: string; value?: string; dark?: string };
export type OwnLook = { id: string; name: string; style: Record<string, string> };
/** What a site stores: only what it adds or changes. A later version may have put more in it. */
export type Own = { [G in Group]?: OwnName[] } & { [F in Family]?: OwnLook[] } & {
  /** Dark mode: when the device of a visitor asks for it, or also when the visitor chooses it. */
  dark?: 'device' | 'choice';
};

/** The names of a site, as `GET /sites/{id}/design` sends them. */
export type Names = { revision: number; own: Own; warnings: Weak[]; /** The site has locations, see src/locations. */ locations?: boolean } & Record<Group, Named[]> & Record<Family, LookStyle[]>;

const VARIABLE: Partial<Record<Group, string>> = { colors: 'c', type: 'text' };

/** What a style is set to for the name `id`. */
export const cssOf = (group: Group, id: string, builtIn: boolean) =>
  `var(--site-${group === 'colors' && builtIn ? '' : (VARIABLE[group] ?? group) + '-'}${id})`;

/** An id for a new name. It never changes, so it says what the first name was. */
export function idFor(name: string, taken: readonly string[]): string {
  const plain = name.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^a-z\d]+/g, '-').replace(/^[-\d]+|-+$/g, '').slice(0, 24).replace(/-$/, '') || 'own';
  for (let n = 1; ; n++) {
    const id = n > 1 ? `${plain}-${n}` : plain;
    if (!taken.includes(id)) return id;
  }
}

/** Put one name or style in, take one out, or leave everything as it is. */
export function withOne<K extends Group | Family>(own: Own, group: K, id: string, next: NonNullable<Own[K]>[number] | null): Own {
  const all = (own[group] ?? []) as { id: string }[];
  const at = all.findIndex((one) => one.id === id);
  const list = at < 0 ? (next ? [...all, next] : all) : next ? all.map((one, i) => (i === at ? next : one)) : all.filter((one) => one.id !== id);
  const { [group]: _, ...rest } = own;
  return (list.length ? { ...rest, [group]: list } : rest) as Own;
}
