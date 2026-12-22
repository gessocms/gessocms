/** The list that somebody came from: the way back to it, and what is the previous and the next item. */
import { queryOf } from './table';
import type { ListQuery } from './api';
import { collectionUrl } from './model';

const KEY = 'gesso:list:';
const recent = new Map<string, string>();

export function rememberList(collection: string, search: string): void {
  recent.set(collection, search);
  try {
    sessionStorage.setItem(KEY + collection, search);
  } catch {
    // Then the way back leads to the whole list after a reload.
  }
}

function lastSearch(collection: string): string {
  const known = recent.get(collection);
  if (known !== undefined) return known;
  try {
    return sessionStorage.getItem(KEY + collection) ?? '';
  } catch {
    return '';
  }
}
export const listUrl = (collection: string) => lastSearch(collection) || collectionUrl(collection);
export const lastQuery = (collection: string): ListQuery => queryOf(lastSearch(collection));
