import { useEffect } from 'preact/hooks';

/**
 * Edits that waited for the server have arrived. `detail` is what was said
 * about them until then, so whoever still shows it takes it away.
 */
export const ARRIVED = 'gesso:arrived';

/** Calls `clear` when the edits that `said` is about are saved after all. */
export function useArrived(said: string | undefined, clear: () => void): void {
  useEffect(() => {
    if (!said) return;
    const heard = (event: Event) => (event as CustomEvent<string>).detail === said && clear();
    addEventListener(ARRIVED, heard);
    return () => removeEventListener(ARRIVED, heard);
  }, [said]);
}
