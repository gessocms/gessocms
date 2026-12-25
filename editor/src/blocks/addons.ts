import { request } from '../api/request';
import type { Choice } from './menu';

/** What somebody wrote into one field, with the name of what it is. A list has entries with fields of their own. */
export interface Value { text?: string; href?: string; src?: string; alt?: string; number?: number; list?: Values[] }
export type Values = Record<string, Value>;

export interface AddonField {
  id: string;
  name: string;
  type: 'text' | 'link' | 'picture' | 'number' | 'list';
  /** It takes more than one line. */
  lines?: boolean;
  /** Of each entry of a list. */
  fields?: AddonField[];
}

/** Something to choose: how a block looks, or how a program works. */
export interface Setting {
  id: string;
  name: string;
  type: 'flag' | 'choice' | 'number' | 'text';
  start: boolean | string | number;
  choices?: { id: string; name: string }[];
  min?: number;
  max?: number;
}

/** A block that an add-on of the site brings. */
export interface AddonBlock {
  /** `corner-shop/week`, as a page names it. */
  block: string;
  name: string;
  about: string;
  search?: string;
  addon: string;
  fields: AddonField[];
  options: Setting[];
  /** What a new one says. */
  start: Values;
}

let known: { site: string; blocks: Promise<AddonBlock[]> } | undefined;

/** The blocks of a site's add-ons. They are asked for once, when somebody wants to add or change one. */
export function loadAddonBlocks(site: string): Promise<AddonBlock[]> {
  if (known?.site === site) return known.blocks;
  const blocks = request<{ blocks: AddonBlock[] }>(`/sites/${encodeURIComponent(site)}/addon-blocks`).then((all) => all.blocks);
  known = { site, blocks };
  blocks.catch(() => (known = undefined));
  return blocks;
}

/** Another add-on was installed, or one is gone. */
export const forgetAddonBlocks = () => void (known = undefined);

/** Such a block in the lists where people choose one. */
export const addonChoice = ({ block, name, about, search, addon, start }: AddonBlock): Choice => ({
  id: `addon:${block}`,
  kind: 'addon',
  name,
  about: about || addon,
  search: `${search ?? ''} ${addon}`,
  start: { props: { block, fields: start } },
});

/** The first words in it, by which people know it. */
export function firstWords(fields: Values | undefined): string {
  for (const value of Object.values(fields ?? {})) {
    const found = value.text?.trim() || value.list?.map(firstWords).find(Boolean);
    if (found) return found;
  }
  return '';
}
