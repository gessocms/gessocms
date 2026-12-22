/** What the tabs of one browser know about each other. */
import type { Journal, Target } from './queue';

const LOCK = 'gesso:tab:';
/** Keeps a background tab on the list of people. The server forgets it after 75 s. */
export const HIDDEN_POLL_MS = 60_000;

export const storage = (): Storage | null => {
  try {
    return localStorage;
  } catch {
    return null;
  }
};

/** Lets other tabs see that this one is alive. The browser frees it when the tab closes or crashes. */
export function hold(client: string): void {
  void navigator.locks?.request(LOCK + client, () => new Promise(() => {}));
}

export async function abandoned(journal: Journal<unknown, Target>): Promise<boolean> {
  if (journal.closed) return true;
  if (!navigator.locks) return Date.now() - journal.at > HIDDEN_POLL_MS;
  return navigator.locks.request(LOCK + journal.client, { ifAvailable: true }, (lock) => lock !== null);
}
