import type { VNode } from 'preact';
import type { Node } from '../state/types';

/** A draft that took in the changes of somebody else, on the screen of one person. */
export interface Mourning {
  site: string;
  /** A page is restored by the history. An item says how. */
  id: string;
  back?: (version: string, only: string[]) => Promise<unknown>;
  /** The fields that changed, or the page before and after. */
  only: string[] | [Node, Node];
  /** A moment of the server before those changes. */
  since: number;
  /** Puts the note about it on the screen, or takes it away. */
  show: (note?: VNode) => void;
  say: (text: string) => void;
}

/** Tells this person if somebody else decided against their words. */
export async function mourn(about: Mourning): Promise<void> {
  try {
    const url = './lost.js';
    const lost: typeof import('./lost') = await (import.meta.env.DEV ? import('./lost') : import(/* @vite-ignore */ url));
    await lost.tellLost(about);
  } catch {
    // It is in the history all the same.
  }
}
