import { readable } from '../ui/time';
import { useEffect, useState } from 'preact/hooks';
import { isRecord } from '../state/guards';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import type { Kind } from './Approval';

type Plan = {
  publish_at: string;
  status: 'pending' | 'failed' | 'stale' | 'published';
  /** Why it did not go out. */
  reason: string | null;
};

export function Schedule({
  id,
  kind = 'page',
  revision,
  busy,
  wait,
}: {
  id: string;
  kind?: Kind;
  revision: string;
  busy: boolean;
  wait: (b: boolean) => void;
}) {
  const url = `/api/editor/${kind}s/${encodeURIComponent(id)}/schedule`;
  const [plan, set] = useState<Plan | null>();
  const [date, change] = useState('');
  const [error, fail] = useState('');
  const errors = useFieldErrors({ publishAt: 'publish_at' });
  useUnsaved(!!date);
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
      return errors.fail(fieldProblem('publish_at', 'Choose a valid future time.'));
    }
    wait(true);
    errors.clear();
    try {
      const r = await fetch(url, {
        method: cancel ? 'DELETE' : 'POST',
        headers: headers(document.cookie),
        body: cancel ? undefined : JSON.stringify({ publish_at: at.toISOString(), revision }),
      });
      const result: unknown = r.status === 204 ? null : await r.json().catch(() => null);
      if (!r.ok) {
        throw isRecord(result) && typeof result.message === 'string' ? result : Error('Could not update schedule.');
      }
      set(cancel ? null : (result as Plan));
      change('');
    } catch (e) {
      errors.fail(e);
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
          {readable(new Date(plan.publish_at))}
          {plan.reason ? ' · ' + plan.reason : plan.status === 'stale' && ' · the draft changed'}
        </p>
      )}
      {plan !== undefined && (
        <details
          onToggle={(event) => {
            const { open, parentElement } = event.currentTarget;
            // It is the last thing in a dialog that scrolls.
            if (open) parentElement!.scrollIntoView({ block: 'nearest' });
          }}
        >
          <summary>{pending ? 'Manage schedule' : 'Schedule publishing'}</summary>
          <p>Edits stop the schedule. Keep Gesso running to publish on time.</p>
          <label>
            Local time · {Intl.DateTimeFormat().resolvedOptions().timeZone}
            <Input
              type="datetime-local"
              value={date}
              disabled={busy}
              onInput={(e) => change(e.currentTarget.value)}
              {...errors.at('publish_at')}
            />
            {errors.note('publish_at')}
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
          {error} <Button onClick={() => reload(retry + 1)}>Retry</Button>
        </p>
      )}
      {errors.rest()}
    </section>
  );
}
