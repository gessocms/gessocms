import { can, everywhere } from '../state/role';
import { t } from '../words';
import type { Ahead } from './Later';

/** What this person can choose for later, as a heading and as an entry in a menu. */
export const laterTitle = (): string =>
  !(can('edit') && everywhere()) ? t('publish.Later.end_date') : can('publish') ? t('publish.Panel.end_date_and_release') : t('publish.Later.release');

/** Whether there is anything of it for this person. */
export const hasLater = (): boolean => can('publish') || (can('edit') && everywhere());

/** The end date and the release of something that is online, where nothing is there to publish. */
export async function showLater(about: Ahead): Promise<void> {
  const url = './later.js';
  const { openLater }: typeof import('./Later') = import.meta.env.DEV ? await import('./Later') : await import(/* @vite-ignore */ url);
  openLater(about);
}
