import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { Problem } from '../ui/loaded';
import { webAddress } from './logic';
import { t } from '../words';

/** What the server puts in front of a question that another installation asks. */
export const VISIT = 'visit&';

const words = {
  going: t('connect.Visit.signing_you_in_at_the'),
  failed: t('connect.Visit.you_are_not_signed_in'),
  retry: t('connect.Visit.try_again'),
  editor: t('connect.Visit.go_to_the_editor'),
};

/**
 * Somebody comes from another installation that asks who they are. It goes on by itself: the server sends an answer
 * to no address but the one that an owner put on the list, and to nobody who is not on it.
 */
export function Visit({ query }: { query: string }) {
  const [error, fail] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    document.title = 'gesso.';
    const wait = new AbortController();
    fail('');
    request<{ to: string }>('/connect/visit', { method: 'POST', body: { query }, signal: wait.signal }).then(({ to }) => {
      if (wait.signal.aborted) return;
      const back = webAddress(to);
      // The question must not come back with the Back button.
      if (back) location.replace(back);
      else fail(t('api.request.that_didnt_work_try_again'));
    }, (cause) => { if (!wait.signal.aborted) fail(messageOf(cause)); });
    return () => wait.abort();
  }, [query, attempt]);
  return <main class="consent">
    <span class="wordmark">{t('connect.Consent.gesso')}<i /></span>
    {error ? <>
      <h1>{words.failed}</h1>
      <Problem>{error}</Problem>
      <div class="settings-actions">
        <Button onClick={() => retry(attempt + 1)}>{words.retry}</Button>
        <a class="g-button g-button--ghost" href="/editor/">{words.editor}</a>
      </div>
    </> : <Skeleton label={words.going} lines={2} />}
  </main>;
}
