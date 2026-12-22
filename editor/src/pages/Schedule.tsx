import { useEffect, useState } from 'preact/hooks';
import { isRecord } from '../state/guards';
import { Button, Input } from '../ui/controls';
import { headers } from './api';

type Plan = {
  publish_at: string;
  status: 'pending' | 'failed' | 'stale' | 'published';
  /** Why it did not go out. */
  reason: string | null;
};

export function Schedule({
  id,
  revision,
  busy,
  wait,
}: {
  id: string;
  revision: string;
  busy: boolean;
  wait: (b: boolean) => void;
}) {
  const url = '/api/editor/pages/' + encodeURIComponent(id) + '/schedule';
  const [plan, set] = useState<Plan | null>();
  const [date, change] = useState('');
  const [error, fail] = useState('');
  const [retry, reload] = useState(0);
  useEffect(() => {
    const c = new AbortController();
    fail('');
    fetch(url, { signal: c.signal })
      .then(async (r) => {
        if (!r.ok) throw Error();
        const p = await r.json();
        if (!c.signal.aborted) set(p);
      })
      .catch(() => {
        if (!c.signal.aborted) fail('Could not load schedule.');
      });
    return () => c.abort();
  }, [url, retry]);

  async function save(cancel: boolean) {
    const at = new Date(date);
    if (!cancel && (!(at.getTime() > Date.now()) || at.getHours() !== Number(date.slice(11, 13)))) {
      fail('Choose a valid future time.');
      return;
    }
    wait(true);
    fail('');
    try {
      const r = await fetch(url, {
        method: cancel ? 'DELETE' : 'POST',
        headers: headers(document.cookie),
        body: cancel ? undefined : JSON.stringify({ publish_at: at.toISOString(), revision }),
      });
      const result: unknown = r.status === 204 ? null : await r.json().catch(() => null);
      if (!r.ok) {
        throw Error(
          isRecord(result) && typeof result.message === 'string' ? result.message : 'Could not update schedule.',
        );
      }
      set(cancel ? null : (result as Plan));
      change('');
    } catch (e) {
      fail((e as Error).message);
    } finally {
      wait(false);
    }
  }
  const pending = plan?.status === 'pending';
  return (
    <section class="publish-time">
      {plan && (
        <p role="status">
          {pending
            ? 'Scheduled for '
            : plan.status === 'stale'
              ? 'Schedule stopped · '
              : plan.status === 'failed'
                ? 'Publishing failed · '
                : 'Published · Scheduled for '}
          {new Date(plan.publish_at).toLocaleString()}
          {plan.reason ? ' · ' + plan.reason : plan.status === 'stale' && ' · the draft changed'}
        </p>
      )}
      {plan !== undefined && (
        <details>
          <summary>{pending ? 'Manage schedule' : 'Schedule publishing'}</summary>
          <p>Edits stop the schedule. Keep Gesso running to publish on time.</p>
          <label>
            Local time · {Intl.DateTimeFormat().resolvedOptions().timeZone}
            <Input
              type="datetime-local"
              value={date}
              disabled={busy}
              onInput={(e) => change(e.currentTarget.value)}
            />
          </label>
          <Button disabled={busy || !date} onClick={() => save(false)}>
            {pending ? 'Reschedule' : 'Schedule'}
          </Button>
          {pending && (
            <Button disabled={busy} onClick={() => save(true)}>
              Cancel schedule
            </Button>
          )}
        </details>
      )}
      {error && (
        <p role="alert">
          {error} {plan === undefined && <Button onClick={() => reload(retry + 1)}>Retry</Button>}
        </p>
      )}
    </section>
  );
}
