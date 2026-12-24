import { csrfFromCookie } from '../api/csrf';
import { forgetUnsaved, mayLeave } from '../ui/unsaved';
import { t } from '../words';

/** End the session on this device. What is typed is saved first, or somebody says that it may go. */
export async function signOut(): Promise<void> {
  if (!mayLeave()) return;
  const host = globalThis.__gesso!;
  try {
    await host.flushPersist();
  } catch {
    if (!confirm(t('pages.entry.some_edits_arent_saved_yet'))) return;
    host.leaving = true;
  }
  const response = await fetch('/api/auth/logout', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: '{}',
  });
  if (!response.ok && response.status !== 401) throw new Error();
  forgetUnsaved();
  location.replace(location.pathname);
}
