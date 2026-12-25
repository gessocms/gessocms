import builtIn from '../../../crates/gesso-core/src/design.json';
import type { Theme } from '../pages/Appearance';
import { palette } from '../pages/themeColors';
import { called, inOwn } from './called';
import { cssOf, type Family, type Group, type LookStyle, type Named, type Own, type OwnLook, type OwnName } from './names';

/** The three colours that are chosen; the others follow from them until they get a value of their own. */
export const PICKED = ['ink', 'paper', 'accent'];

/** `own` in the places of what every site has, and what is left of it after that. As `merged` in design.rs. */
function merged<T extends { id: string }>(every: readonly T[], own: readonly T[] = []): (T & { builtIn: boolean; changed: boolean })[] {
  const mine = new Map(own.map((one) => [one.id, one]));
  return [
    ...every.map((one) => ({ ...one, ...mine.get(one.id), builtIn: true, changed: mine.has(one.id) })),
    ...own.filter((one) => !every.some(({ id }) => id === one.id)).map((one) => ({ ...one, builtIn: false, changed: false })),
  ];
}

/** Every name of a group, with the value it has in a theme that may not be saved yet. */
export function names(own: Own, group: Group, theme: Theme): Named[] {
  const worked: Record<string, string> = group === 'colors' ? palette(theme) : {};
  return inOwn(merged<OwnName>(builtIn[group], own[group])).map(({ value, ...one }) => ({
    ...one,
    value: value ?? worked[one.id] ?? '',
    css: cssOf(group, one.id, one.builtIn),
  }));
}

export const styles = (own: Own, family: Family): LookStyle[] =>
  inOwn(merged<OwnLook>(builtIn[family] as unknown as OwnLook[], own[family]));

/** The name to store for one that may be shown in another language. */
export const stored = (kind: Group | Family, id: string, name: string): string => {
  const english = (builtIn[kind] as { id: string; name: string }[]).find((one) => one.id === id)?.name;
  return english !== undefined && called(english) === name ? english : name;
};

/** The value a name has when the site says nothing about it. */
export const startOf = (group: Group, id: string): string | undefined =>
  (builtIn[group] as OwnName[]).find((one) => one.id === id)?.value;

/** Every name as a custom property, for a sample outside the page. */
export function variables(own: Own, theme: Theme): Record<string, string> {
  const all = (['colors', 'type', 'space', 'radius'] as const).flatMap((group) => names(own, group, theme));
  return Object.fromEntries(all.map(({ css, value }) => [css.slice(4, -1), value]));
}
