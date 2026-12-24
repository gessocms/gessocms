/** Tells the menu which kind of post is open. The address of a post does not say it. */
const listeners = new Set<(collection: string) => void>();
let last: string | undefined;

export function opened(collection: string): void {
  last = collection;
  listeners.forEach((hear) => hear(collection));
}
export function onOpened(hear: (collection: string) => void): () => void {
  listeners.add(hear);
  if (last) hear(last);
  return () => {
    listeners.delete(hear);
  };
}
