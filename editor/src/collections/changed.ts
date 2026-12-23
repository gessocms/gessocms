/** Tell the navigation and other screens that collections came, went or changed their names. */
const CHANGED = 'gesso:collections';
export const collectionsChanged = () => dispatchEvent(new Event(CHANGED));
export function onCollections(follow: () => void): () => void {
  addEventListener(CHANGED, follow);
  return () => removeEventListener(CHANGED, follow);
}
