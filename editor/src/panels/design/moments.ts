import { states } from 'virtual:styles/all';
import { blockOf } from '../../blocks/registry';
import type { StateName } from '../../state/types';

/** Whether a block of this kind can look different in a state: `has_state` in gesso-core's blocks.rs. */
export function hasState(kind: string, state: StateName): boolean {
  const block = blockOf(kind);
  const on: Record<string, boolean | undefined> = { blocks: !!block && kind !== 'part', links: block?.states, folds: block?.opens };
  return !!on[states[state].on];
}

/** Whether a block of this kind can have a style under this key, such as `mobile:open:color`. */
export const mayHave = (kind: string, key: string): boolean =>
  key.split(':').slice(0, -1).every((part) => !Object.hasOwn(states, part) || hasState(kind, part as StateName));
