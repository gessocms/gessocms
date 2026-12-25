import { messageOf } from '../api/request';
import { announce } from '../ui/notice';
import { go } from '../ui/route';
import { t } from '../words';
import { collectionsChanged, createCollection } from './api';
import { newItemUrl } from './newItem';

/**
 * From nothing to an empty post: the posts, their layout and the page that lists them. Visitors see
 * none of it before the first post is published.
 */
export async function startPosts(siteId: string): Promise<void> {
  const id = await makePosts(siteId);
  if (id) go(newItemUrl(id));
}

/** The posts alone, for whoever stays where they are. What went wrong is said here. */
export async function makePosts(siteId: string): Promise<string | undefined> {
  try {
    const made = await createCollection(siteId, { name: t('collections.posts.name'), kit: 'posts', related: false, pages: true });
    collectionsChanged();
    return made.id;
  } catch (cause) {
    announce(messageOf(cause));
  }
}
