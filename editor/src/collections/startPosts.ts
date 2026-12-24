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
  try {
    const made = await createCollection(siteId, { name: t('collections.posts.name'), kit: 'posts', related: false, pages: true });
    collectionsChanged();
    go(newItemUrl(made.id));
  } catch (cause) {
    announce(messageOf(cause));
  }
}
