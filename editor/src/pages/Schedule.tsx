import { readable } from '../ui/time';
import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { isRecord } from '../state/guards';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import type { Kind } from './Approval';
import { isAhead, keepTime, localInput, tomorrow, type Plan } from './plans';

export function Schedule({
  id,
  kind = 'page',
  revision,
  busy,
  wait,
  also,
  direct,
}: {
  id: string;
  kind?: Kind;
  revision: string;
  busy: boolean;
  wait: (b: boolean) => void;
  /** Drafts that go live at the same moment. */
  also?: ReadonlySet<string>;
  /** Somebody came here to choose a time, so the form is open and has its own way out. */
  direct?: {
    /** Something keeps it from being published at all. */
    refused: boolean;
    close: () => void;
    done: (plan: Plan | null) => void;
    /** What belongs between the time and the buttons. */
    more?: ComponentChildren;
  };
}) {
  const url = `/api/editor/${kind}s/${encodeURIComponent(id)}/schedule`;
  const [plan, set] = useState<Plan | null>();
  // The planned time is there to be corrected, and only a change of it is unsaved.
  const planned = plan && plan.status !== 'published' && isAhead(plan) ? localInput(plan.publish_at) : '';
  const [typed, change] = useState<string>();
  const [first] = useState(tomorrow);
  const date = typed ?? (planned || (direct ? first : ''));
  const [error, fail] = useState('');
  const errors = useFieldErrors({ publishAt: 'publish_at' });
  useUnsaved(!!typed && typed !== planned);
  const [retry, reload] = useState(0);
  const box = useRef<HTMLElement>(null);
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

  /** `both` calls off what was planned for the same time as well. */
  async function save(cancel: boolean, both = false) {
    const at = new Date(date);
    if (!cancel && (!(at.getTime() > Date.now()) || at.getHours() !== Number(date.slice(11, 13)))) {
      return errors.fail(fieldProblem('publish_at', 'Choose a valid future time.'));
    }
    wait(true);
    errors.clear();
    try {
      const r = await fetch(both ? url + '?with=true' : url, {
        method: cancel ? 'DELETE' : 'POST',
        headers: headers(document.cookie),
        body: cancel ? undefined : JSON.stringify({ publish_at: at.toISOString(), revision, with: [...(also ?? [])] }),
      });
      const result: unknown = r.status === 204 ? null : await r.json().catch(() => null);
      if (!r.ok) {
        throw isRecord(result) && typeof result.message === 'string' ? result : Error('Could not update schedule.');
      }
      const next = cancel ? null : (result as Plan);
      set(next);
      change(undefined);
      direct?.done(next);
    } catch (e) {
      errors.fail(e);
    } finally {
      wait(false);
    }
  }
  async function keep(stopped: Plan) {
    wait(true);
    errors.clear();
    try {
      set(await keepTime(kind, id, stopped));
      change(undefined);
      // Its button is gone now. The cursor stays with the schedule.
      requestAnimationFrame(() => box.current?.querySelector('summary')?.focus());
    } catch (e) {
      errors.fail(e);
    } finally {
      wait(false);
    }
  }
  const pending = plan?.status === 'pending';
  const stopped = plan?.status === 'stale' && isAhead(plan) ? plan : undefined;
  const others = (pending && plan.with) || [];
  const all = (also?.size ?? 0) + 1;
  const go = (
    <Button
      variant={direct ? 'primary' : 'secondary'}
      disabled={busy || !date || direct?.refused || (pending && date === planned && all === 1)}
      onClick={() => save(false)}
    >
      {(pending ? 'Reschedule' : 'Schedule') + (all > 1 ? ` all ${all}` : '')}
    </Button>
  );
  const off = pending && (others.length ? (
    <>
      <Button disabled={busy} onClick={() => save(true)}>Cancel only this one</Button>
      <Button disabled={busy} onClick={() => save(true, true)}>Cancel all {others.length + 1}</Button>
    </>
  ) : (
    <Button disabled={busy} onClick={() => save(true)}>
      Cancel schedule
    </Button>
  ));
  const about = (
    <p>
      The draft goes live as it is then. An edit that somebody has to approve stops the schedule. Keep Gesso running
      to publish on time.
    </p>
  );
  const form = (
    <>
      <label>
        Local time · {Intl.DateTimeFormat().resolvedOptions().timeZone}
        <Input
          type="datetime-local"
          value={date}
          disabled={busy}
          autoFocus={!!direct}
          onInput={(e) => change(e.currentTarget.value)}
          {...errors.at('publish_at')}
        />
        {errors.note('publish_at')}
      </label>
      {others.length > 0 && (
        <p>
          Planned for the same time: {others.slice(0, 5).map((other) => `“${other.title || 'Untitled'}”`).join(', ')}
          {others.length > 5 && ` and ${others.length - 5} more`}.
        </p>
      )}
    </>
  );
  return (
    <section class="publish-time" ref={box}>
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
      {stopped && (
        <Button disabled={busy} onClick={() => void keep(stopped)}>
          Keep the time
        </Button>
      )}
      {plan !== undefined && direct && (
        <>
          {form}
          {direct.more}
          {about}
          <div class="confirm-actions">
            <Button disabled={busy} onClick={direct.close}>Close</Button>
            {off}
            {go}
          </div>
        </>
      )}
      {plan !== undefined && !direct && (
        <details
          onToggle={(event) => {
            const { open, parentElement } = event.currentTarget;
            // It is the last thing in a dialog that scrolls.
            if (open) parentElement!.scrollIntoView({ block: 'nearest' });
          }}
        >
          <summary>{pending ? 'Manage schedule' : stopped ? 'Choose another time' : 'Schedule publishing'}</summary>
          {about}
          {form}
          {go}
          {off}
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
