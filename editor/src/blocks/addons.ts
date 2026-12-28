import { request } from '../api/request';
import { blockOf } from './registry';
import type { Choice } from './menu';
import { t } from '../words';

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

interface Offered { blocks: AddonBlock[]; /** What an owner let in from other services. */ outside?: { id: string; name: string }[] }

let known: { site: string; all: Promise<Offered> } | undefined;

/** What a site has beside its own blocks. It is asked for once, when somebody wants to add or change one. */
function load(site: string): Promise<Offered> {
  if (known?.site === site) return known.all;
  const all = request<Offered>(`/sites/${encodeURIComponent(site)}/addon-blocks`);
  known = { site, all };
  all.then(({ blocks }) => (blockOf('addon')!.called = Object.fromEntries(blocks.map(({ block, name }) => [block, name]))), () => {});
  all.catch(() => (known = undefined));
  return all;
}

/** The blocks of a site's add-ons. */
export const loadAddonBlocks = (site: string): Promise<AddonBlock[]> => load(site).then(({ blocks }) => blocks);

/** The same for the lists where people choose what to add, and after them what comes from other services. */
export const loadChoices = (site: string): Promise<Choice[]> => load(site).then(({ blocks, outside = [] }) => [
  ...blocks.map(addonChoice),
  ...outside.map(({ id, name }): Choice => ({ id: `code:${id}`, kind: 'embed', name, about: t('blocks.addons.from_another_service'), start: { props: { href: `code:${id}`, text: name } } })),
]);

/** Another add-on was installed, one is gone, or an owner let something else in. */
export const forgetAddonBlocks = () => void (known = undefined);

/** Such a block in the lists where people choose one. */
export const addonChoice = ({ block, name, about, search, addon, start }: AddonBlock): Choice => ({
  id: `addon:${block}`,
  kind: 'addon',
  name,
  about: about || addon,
  search: `${search ?? ''} ${addon}`,
  // As wide as its column, as in the preview before installing.
  start: { props: { block, fields: start }, style: { width: '100%' } },
});
