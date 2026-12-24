import type { ComponentChildren } from 'preact';
import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { LoadError, useLoaded } from '../ui/loaded';
import { readable } from '../ui/time';
import { useUnsaved } from '../ui/unsaved';
import { history as words } from '../words/history';
import './history.css';

export interface VersionRow {
  id: string;
  /** Who or what gave it one. Empty for what went online. */
  name: string;
  kind: 'named' | 'published' | 'safety';
  /** Unknown when the account is gone. */
  author: string | null;
  created_at: number;
}

export const titleOf = ({ name, kind }: VersionRow) => name || words.kinds[kind];

interface Props<T> {
  title?: string;
  empty?: string;
  rows: (signal: AbortSignal) => Promise<VersionRow[]>;
  read: (row: VersionRow, signal: AbortSignal) => Promise<T>;
  /** Shows `version`, and what is different in `next` when there is something to compare. */
  view: (before: T | undefined, after: T) => ComponentChildren;
  /** What is there now, to compare a version with. */
  now?: T;
  restore?: { label: string; run: (row: VersionRow) => Promise<void> };
  /** Keep what is there now under a name. */
  keep?: (name: string) => Promise<void>;
  remove?: (row: VersionRow) => Promise<void>;
  close: () => void;
}

/** Earlier versions in a list for the keyboard, beside the thing itself as it was. */
export function History<T>({ title = words.title, empty = words.empty, rows, read, view, now, restore, keep, remove, close }: Props<T>) {
  const id = useId();
  const { value: list, error, reload } = useLoaded(rows, []);
  const [chosen, choose] = useState('');
  const [since, compareNow] = useState(false);
  const [shown, show] = useState<{ id: string; version: T; before?: T }>();
  const [problem, fail] = useState('');
  const [attempt, retry] = useState(0);
  const [busy, wait] = useState(false);
  const [doomed, doom] = useState(false);
  const [name, setName] = useState('');
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(!!name.trim());
  const box = useRef<HTMLUListElement>(null);
  const row = list?.find((r) => r.id === chosen);

  useEffect(() => {
    if (!list?.length || list.some((r) => r.id === chosen)) return;
    choose(list[0]!.id);
  }, [list]);
  // Before anybody has to look for it.
  useEffect(() => {
    if (list?.length) box.current?.focus();
  }, [!!list?.length]);
  useEffect(() => {
    doom(false);
    fail('');
    if (!row) return;
    const abort = new AbortController();
    // The one that was there before it, for what was new in it.
    const older = list![list!.indexOf(row) + 1];
    // Arrow keys pass over many of them.
    const timer = setTimeout(() => {
      Promise.all([read(row, abort.signal), older && read(older, abort.signal)]).then(
        ([version, before]) => abort.signal.aborted || show({ id: row.id, version, before: before || undefined }),
        (cause) => abort.signal.aborted || fail(messageOf(cause)),
      );
    }, 120);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [chosen, list, attempt]);

  async function act(work: () => Promise<void>, refuse: (cause: unknown) => void = (cause) => fail(messageOf(cause))) {
    if (busy) return;
    wait(true);
    fail('');
    errors.clear();
    try {
      await work();
    } catch (cause) {
      refuse(cause);
    } finally {
      wait(false);
    }
  }
  function move(event: KeyboardEvent) {
    if (!list) return;
    const at = list.findIndex((r) => r.id === chosen);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: list.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const next = list[Math.max(0, Math.min(list.length - 1, to))]!;
    choose(next.id);
    document.getElementById(`${id}-${next.id}`)?.scrollIntoView({ block: 'nearest' });
  }
  const ready = shown?.id === chosen ? shown : undefined;

  return (
    <Dialog title={title} class="history-dialog" onDismiss={() => void (!busy && mayClose() && close())}>
      {error && <LoadError retry={reload}>{words.failed}</LoadError>}
      {!list && !error && <p role="status">{words.loading}</p>}
      {list?.length === 0 && <p>{empty}</p>}
      {!!list?.length && (
        <div class="history-body">
          <div>
            <ul ref={box} role="listbox" tabIndex={0} aria-label={words.list} aria-describedby={`${id}-hint`}
              aria-activedescendant={chosen ? `${id}-${chosen}` : undefined} onKeyDown={move}>
              {list.map((r) => (
                <li key={r.id} id={`${id}-${r.id}`} role="option" aria-selected={r.id === chosen} onClick={() => choose(r.id)}>
                  <strong>{titleOf(r)}</strong>
                  <small>{readable(r.created_at)}{r.kind !== 'safety' && ` · ${r.author ?? words.former}`}</small>
                </li>
              ))}
            </ul>
            <p id={`${id}-hint`} class="history-hint">{words.hint}</p>
          </div>
          <section aria-label={row && titleOf(row)}>
            {now !== undefined && (
              <div class="view-toggle" role="group" aria-label={words.what}>
                <button type="button" aria-pressed={!since} onClick={() => compareNow(false)}>{words.sinceBefore}</button>
                <button type="button" aria-pressed={since} onClick={() => compareNow(true)}>{words.untilNow}</button>
              </div>
            )}
            {problem && <p class="field-error" role="alert">{problem} {!ready && <Button onClick={() => retry((n) => n + 1)}>{words.again}</Button>}</p>}
            {!ready && !problem && <p role="status">{words.loading}</p>}
            {ready && (
              <div class="history-shown" aria-live="polite">
                {since && now !== undefined ? view(ready.version, now) : <>
                  {!ready.before && <p class="muted">{words.first}</p>}
                  {view(ready.before, ready.version)}
                </>}
              </div>
            )}
            {row && ready && (
              <div class="confirm-actions">
                {remove && row.kind === 'named' && (doomed ? <>
                  <span>{words.removeSure}</span>
                  <Button disabled={busy} onClick={() => doom(false)}>{words.removeNo}</Button>
                  <Button variant="danger" disabled={busy} onClick={() => void act(async () => {
                    await remove(row);
                    choose('');
                    reload();
                  })}>{words.removeYes}</Button>
                </> : <Button variant="ghost" disabled={busy} onClick={() => doom(true)}>{words.remove}</Button>)}
                {restore && !doomed && (
                  <Button variant="primary" disabled={busy} onClick={() => void act(() => restore.run(row))}>{busy ? words.restoring : restore.label}</Button>
                )}
              </div>
            )}
          </section>
        </div>
      )}
      {keep && (
        <form class="history-save" onSubmit={(event) => {
          event.preventDefault();
          if (!name.trim()) return;
          void act(async () => {
            await keep(name.trim());
            setName('');
            done();
            reload();
          }, errors.fail);
        }}>
          <label>
            {words.keepNow}
            <Input value={name} maxLength={80} placeholder={words.name} disabled={busy} onInput={(e) => { errors.clear(); setName(e.currentTarget.value); }} {...errors.at('name')} />
          </label>
          <Button type="submit" disabled={busy || !name.trim()}>{words.keep}</Button>
          {errors.note('name')}
          {errors.rest()}
        </form>
      )}
    </Dialog>
  );
}
