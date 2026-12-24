import { menu } from 'virtual:blocks/menu';
import type { BlockKind } from './registry';

/** What a new block has in it. */
export interface Start {
  props?: Record<string, unknown>;
  style?: Record<string, string>;
  children?: ({ kind: BlockKind } & Omit<Start, 'children'>)[];
}

/** An entry of the menus: a block, or one of the things that a block can be. */
export interface Choice {
  id: string;
  kind: BlockKind;
  name: string;
  about: string;
  search?: string;
  start?: Start;
}

/** What is written most often comes first. */
export const CHOICES = menu;

export const choiceOf = (id: string): Choice | undefined => CHOICES.find((choice) => choice.id === id);
