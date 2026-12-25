import type { Kind } from './api';
import { t } from '../words';

/** In the menus of pages and items. Apart from the other words, which load with the screen. */
export const LANGUAGES = t('pages.settingsTabs.languages');

/** Load the list of languages when it is first asked for. Rejects when it cannot be loaded. */
export async function showLanguages(kind: Kind, id: string): Promise<void> {
  const url = './languages.js';
  const { openLanguages }: typeof import('./Languages') = await (import.meta.env.DEV ? import('./Languages') : import(/* @vite-ignore */ url));
  openLanguages(kind, id);
}
