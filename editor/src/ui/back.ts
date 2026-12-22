type Ask = (event: Event) => boolean;
let ask: Ask | undefined;

/** Unsaved input wants to be asked before the screen changes. */
export const askBeforeBack = (question?: Ask) => { ask = question; };

/**
 * Follow the browser's Back and Forward. Listeners of `window` run in the order
 * they were added, so a form cannot stop those of the screen around it. They
 * ask here instead.
 */
export function onBack(follow: () => void): () => void {
  const listen = (event: Event) => { if (!ask || ask(event)) follow(); };
  addEventListener('popstate', listen);
  return () => removeEventListener('popstate', listen);
}
