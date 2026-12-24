import { collectionUrl } from './model';
import { newItemId } from './ids';

/** The address of an empty new item. The server hears of it with the first edit. */
export const newItemUrl = (collection: string) => collectionUrl(collection) + '&new=' + newItemId();

/** Makes a place for posts on a site that has none, and opens an empty one. */
export async function firstPost(siteId: string): Promise<void> {
  const url = './startPosts.js';
  const { startPosts } = await (import.meta.env.DEV ? import('./startPosts') : (import(/* @vite-ignore */ url) as Promise<typeof import('./startPosts')>));
  await startPosts(siteId);
}
