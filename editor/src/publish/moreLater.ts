import { can, everywhere } from '../state/role';
import { t } from '../words';
import type { Ahead, Ticked } from './Later';

/** What this person can choose for later, as a heading and as an entry in a menu. */
export const laterTitle = (): string =>
  !(can('edit') && everywhere()) ? t('publish.Later.end_date') : can('publish') ? t('publish.Panel.end_date_and_release') : t('publish.Later.release');

/** Whether there is anything of it for this person. */
export const hasLater = (): boolean => can('publish') || (can('edit') && everywhere());

/** The end date and the release of something that is online, where nothing is there to publish. */
export async function showLater(about: Ahead): Promise<void> {
  (await load()).openLater(about);
}

/** Put the rows that are ticked into one release. */
export async function putTicked(about: Ticked & { closed: (done: boolean) => void }): Promise<void> {
  (await load()).openTicked(about);
}

function load(): Promise<typeof import('./Later')> {
  const url = './later.js';
  return import.meta.env.DEV ? import('./Later') : import(/* @vite-ignore */ url);
}
