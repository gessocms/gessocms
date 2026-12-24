import { collectionUrl } from './model';
import { newItemId } from './ids';

/** The address of an empty new item. The server hears of it with the first edit. */
export const newItemUrl = (collection: string) => collectionUrl(collection) + '&new=' + newItemId();
