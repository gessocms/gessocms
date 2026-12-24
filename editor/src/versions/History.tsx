import type { ComponentChildren } from 'preact';
import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { shortDay } from '../ui/time';
import { useUnsaved } from '../ui/unsaved';
import './history.css';
import { t } from '../words';

export interface VersionRow {
  id: string;
  /** Who or what gave it one. Empty for what went online. */
  name: string;
  kind: 'named' | 'published' | 'safety';
  /** Unknown when the account is gone. */
  author: string | null;
  created_at: number;
  /** It was online before, and somebody put it back. */
  put_back?: boolean;
}

const KINDS = { published: t('versions.history.kinds.published'), safety: t('versions.history.kinds.safety'), named: t('versions.history.kinds.named') };
export const titleOf = ({ name, kind, put_back }: VersionRow) => name || (put_back ? t('versions.history.putBack') : KINDS[kind]);
/** The rows that say what changed before anybody chooses them. Each has to be read for it. */
const TOLD = 8;

const clock = new Intl.DateTimeFormat(undefined, { timeStyle: 'short' });

/** What a version is compared with: one that went online with the one that was online before it. */
export const beforeIt = (list: VersionRow[], row: VersionRow): VersionRow | undefined => {
  const older = list.slice(list.indexOf(row) + 1);
  return (row.kind === 'published' && older.find(({ kind }) => kind === 'published')) || older[0];
};

/** Rows of one day together, newest first as they come. */
export function byDay(rows: VersionRow[], now = Date.now()): { day: string; rows: VersionRow[] }[] {
  const days: { day: string; rows: VersionRow[] }[] = [];
  const today = shortDay(now, now), yesterday = shortDay(now - 864e5, now);
  for (const row of rows) {
    const date = shortDay(row.created_at, now);
    const day = date === today ? t('versions.history.today') : date === yesterday ? t('versions.history.yesterday') : date;
    if (days.at(-1)?.day === day) days.at(-1)!.rows.push(row);
    else days.push({ day, rows: [row] });
  }
  return days;
}

interface Props<T> {
  title?: string;
  empty?: string;
  rows: (signal: AbortSignal) => Promise<VersionRow[]>;
  read: (row: VersionRow, signal: AbortSignal) => Promise<T>;
  /** Visitors see it, so the newest one that went online is what they see. */
  live?: boolean;
  /** What restoring one does. */
  hint?: string;
  /** Shows `version`, and what is different in `next` when there is something to compare. */
  view: (before: T | undefined, after: T) => ComponentChildren;
  /** What was new in one, in a few words. */
  gist?: (before: T, after: T) => string;
  /** What is there now, to compare a version with. */
  now?: T;
  restore?: { label: string; run: (row: VersionRow) => Promise<void> };
  /** Keep what is there now under a name. */
  keep?: (name: string) => Promise<void>;
  remove?: (row: VersionRow) => Promise<void>;
  close: () => void;
}

/** Earlier versions in a list for the keyboard, beside the thing itself as it was. */
export function History<T>({ title = t('versions.history.title'), empty = t('versions.history.empty'), live, hint, rows, read: load, view, gist, now, restore, keep, remove, close }: Props<T>) {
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
  const seen = live ? list?.find(({ kind }) => kind === 'published')?.id : undefined;
  // What visitors see now has its own way back, "Back to what is live".
  const back = row?.id === seen ? undefined : restore;

  /** Versions never change, so each is read once while this is open. */
  const { current: known } = useRef({ all: new Map<string, Promise<T>>(), open: new AbortController() });
  useEffect(() => () => known.open.abort(), []);
  const read = (of: VersionRow): Promise<T> => {
    const old = known.all.get(of.id);
    if (old) return old;
    const now = load(of, known.open.signal);
    known.all.set(of.id, now);
    now.catch(() => known.all.delete(of.id));
    return now;
  };
  const [gists, say] = useState<Record<string, string>>({});
  useEffect(() => {
    if (!list || !gist) return;
    let gone = false;
    void (async () => {
      // One after the other: nobody waits for these.
      for (const of of list.slice(0, TOLD)) {
        const older = beforeIt(list, of);
        if (!older) return;
        const [after, before] = [await read(of), await read(older)];
        if (gone) return;
        say((all) => ({ ...all, [of.id]: gist(before, after) }));
      }
    })().catch(() => {});
    return () => void (gone = true);
  }, [list]);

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
    let gone = false;
    // The one that was there before it, for what was new in it.
    const older = beforeIt(list!, row);
    // Arrow keys pass over many of them.
    const timer = setTimeout(() => {
      Promise.all([read(row), older && read(older)]).then(
        ([version, before]) => {
          if (gone) return;
          show({ id: row.id, version, before: before || undefined });
          if (gist && before) say((all) => ({ ...all, [row.id]: gist(before, version) }));
        },
        (cause) => gone || fail(messageOf(cause)),
      );
    }, 120);
    return () => {
      clearTimeout(timer);
      gone = true;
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
      {error && <LoadError retry={reload}>{t('versions.history.failed')}</LoadError>}
      {!list && !error && <Skeleton label={t('versions.history.loading')} lines={5} />}
      {list?.length === 0 && <Empty title={t('versions.history.none')}>{empty}</Empty>}
      {!!list?.length && (
        <div class="history-body">
          <div>
            <ul ref={box} role="listbox" tabIndex={0} aria-label={t('versions.history.list')} aria-describedby={`${id}-hint`}
              aria-activedescendant={chosen ? `${id}-${chosen}` : undefined} onKeyDown={move}>
              {byDay(list).map(({ day, rows }) => (
                <li key={day} role="group" aria-label={day}>
                  <span class="history-day" aria-hidden="true">{day}</span>
                  <ul role="none">
                    {rows.map((r) => (
                      <li key={r.id} id={`${id}-${r.id}`} role="option" aria-selected={r.id === chosen} onClick={() => choose(r.id)}>
                        <strong>{titleOf(r)}</strong>
                        {gists[r.id] && <span>{gists[r.id]}</span>}
                        <small>{clock.format(r.created_at)}{r.kind !== 'safety' && ` · ${r.author ?? t('versions.history.former')}`}</small>
                        {r.id === seen && <Badge tone="good">{t('versions.history.now')}</Badge>}
                      </li>
                    ))}
                  </ul>
                </li>
              ))}
            </ul>
            <p id={`${id}-hint`} class="history-hint">{t('versions.history.hint')}</p>
          </div>
          <section aria-label={row && titleOf(row)}>
            {now !== undefined && (
              <div class="view-toggle" role="group" aria-label={t('versions.history.what')}>
                <button type="button" aria-pressed={!since} onClick={() => compareNow(false)}>{t('versions.history.sinceBefore')}</button>
                <button type="button" aria-pressed={since} onClick={() => compareNow(true)}>{t('versions.history.untilNow')}</button>
              </div>
            )}
            {problem && <Problem retry={ready ? undefined : () => retry((n) => n + 1)}>{problem}</Problem>}
            {!ready && !problem && <Skeleton label={t('versions.history.loading')} lines={6} />}
            {ready && (
              <div class="history-shown" aria-live="polite">
                {since && now !== undefined ? view(ready.version, now) : <>
                  {!ready.before && <p class="muted">{t('versions.history.first')}</p>}
                  {view(ready.before, ready.version)}
                </>}
              </div>
            )}
            {row && ready && (
              <div class="confirm-actions">
                {hint && back && !doomed && <span class="muted">{hint}</span>}
                {remove && row.kind === 'named' && (doomed ? <>
                  <span>{t('versions.history.removeSure')}</span>
                  <Button disabled={busy} onClick={() => doom(false)}>{t('versions.history.removeNo')}</Button>
                  <Button variant="danger" disabled={busy} onClick={() => void act(async () => {
                    await remove(row);
                    choose('');
                    reload();
                  })}>{t('versions.history.removeYes')}</Button>
                </> : <Button variant="ghost" disabled={busy} onClick={() => doom(true)}>{t('versions.history.remove')}</Button>)}
                {back && !doomed && (
                  <Button variant="primary" disabled={busy} onClick={() => void act(() => back.run(row))}>{busy ? t('versions.history.restoring') : back.label}</Button>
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
            {t('versions.history.keepNow')}
            <Input value={name} maxLength={80} placeholder={t('versions.history.name')} disabled={busy} onInput={(e) => { errors.clear(); setName(e.currentTarget.value); }} {...errors.at('name')} />
          </label>
          <Button type="submit" disabled={busy || !name.trim()}>{t('versions.history.keep')}</Button>
          {errors.note('name')}
          {errors.rest()}
        </form>
      )}
    </Dialog>
  );
}
