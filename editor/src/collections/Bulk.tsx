import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Dialog, Select } from '../ui/controls';
import { AlsoDrafts } from '../publish/AlsoDrafts';
import { bulk, draftsFor } from './api';
import { chosenAtFirst, rememberLeft, type NamedDraft } from '../publish/checks';
import { FieldControl } from './FieldControl';
import { countText, isEmpty, itemUrl, type Choice, type Collection, type Data, type Value } from './model';
import type { MediaItem } from '../media/api';
import type { RowSource } from './rows';
import { BULK, chosenCount, type BulkAction, type Selection } from './table';

/** The most the server takes at once. */
const CHUNK = 200;
/** The most drafts that go out together with others. */
const WITH = 100;

interface Outcome {
  done: number;
  /** Drafts that went out with them. */
  also: number;
  failed: { id: string; title: string; message: string }[];
  /** Nobody got to these. */
  left: number;
}

/** What can be done with the rows that are chosen. */
export function BulkBar({ collection, siteId, actions, selection, total, source, clear, done }: {
  collection: Collection; siteId: string; actions: BulkAction[]; selection: Selection; total: number; source: RowSource; clear: () => void; done: () => void;
}) {
  const [asking, ask] = useState<BulkAction>();
  const count = chosenCount(selection, total);
  const items = countText(count, collection);
  return (
    <div class="bulk-bar" role="region" aria-label="Chosen items">
      <strong role="status">{items} chosen</strong>
      <span>
        {actions.map((action) => <Button key={action} variant={action === 'trash' || action === 'delete' ? 'danger' : 'secondary'} onClick={() => ask(action)}>{BULK[action].name}</Button>)}
        <Button variant="ghost" onClick={clear}>Clear</Button>
      </span>
      {asking && <BulkDialog key={asking} action={asking} items={items} count={count} {...{ collection, siteId, selection, source }} close={() => ask(undefined)} done={() => {
        ask(undefined);
        done();
      }} />}
    </div>
  );
}

const QUESTIONS: Record<Exclude<BulkAction, 'set'>, (n: number) => string> = {
  publish: () => 'Each of them goes on the site as its draft is now. Those that are not complete are left out, and you see which.',
  unpublish: () => 'They leave the site at once. The drafts stay.',
  trash: () => 'They leave the site at once. You can restore them from the trash.',
  restore: () => 'They come back as drafts.',
  delete: (n) => `${n === 1 ? 'It is' : 'They are'} deleted for good, with versions and comments. It cannot be undone.`,
};

type How = 'add' | 'remove' | 'set';
/** What a change of one field sends. Without a value, only `set` does something: it empties the field. */
export function changeOf(how: How, key: string, value: Value | undefined): { set?: Data; unset?: string[]; add?: Data; remove?: Data } | undefined {
  if (isEmpty(value)) return how === 'set' ? { unset: [key] } : undefined;
  return { [how]: { [key]: value! } };
}

function BulkDialog({ action, items, count, collection, siteId, selection, source, close, done }: {
  action: BulkAction; items: string; count: number; collection: Collection; siteId: string; selection: Selection; source: RowSource; close: () => void; done: () => void;
}) {
  const { name, doing } = BULK[action];
  const [progress, tell] = useState<number>();
  const [outcome, end] = useState<Outcome>();
  const [error, fail] = useState('');
  const [detach, setDetach] = useState(false);
  const [key, setKey] = useState('');
  const [value, setValue] = useState<Value>();
  const [refs, setRefs] = useState<ReadonlyMap<string, Choice>>(new Map());
  const [media, setMedia] = useState<ReadonlyMap<string, MediaItem>>(new Map());
  const [drafts, find] = useState<NamedDraft[] | null>(action === 'publish' ? null : []);
  const [also, choose] = useState<ReadonlySet<string>>(new Set());
  const abort = useRef<AbortController | null>(null);
  const field = collection.fields.find((f) => f.key === key);
  const [chosenHow, setHow] = useState<How>('add');
  const several = !!field && (field.type === 'multiref' || field.type === 'gallery' || (field.type === 'select' && !!field.options.multiple));
  const how = several ? chosenHow : 'set';
  const danger = action === 'trash' || action === 'delete';

  // The same ones that the question was about.
  const known = useRef<string[] | null>(null);
  const idsOf = async (signal: AbortSignal) =>
    (known.current ??= selection.all ? (await source.idsOf(0, Infinity, signal)).filter((id) => !selection.ids.has(id)) : [...selection.ids]);
  // Whoever publishes many posts hears of their drafts like whoever publishes one.
  useEffect(() => {
    if (action !== 'publish') return;
    const stop = new AbortController();
    void (async () => {
      const ids = await idsOf(stop.signal);
      const found = new Map<string, NamedDraft>();
      for (let at = 0; at < ids.length && found.size < WITH && !stop.signal.aborted; at += CHUNK) {
        for (const draft of (await draftsFor(collection.id, ids.slice(at, at + CHUNK), [...found.keys()])).drafts) found.set(draft.id, draft);
      }
      for (const id of ids) found.delete(id);
      return [...found.values()].slice(0, WITH);
    })().then((list) => {
      if (stop.signal.aborted) return;
      choose(chosenAtFirst(list));
      find(list);
    }, () => {
      if (stop.signal.aborted) return;
      find([]);
      fail('Couldn’t check whether they name drafts.');
    });
    return () => stop.abort();
  }, []);

  async function run() {
    const stop = (abort.current = new AbortController());
    tell(0);
    fail('');
    const out: Outcome = { done: 0, also: 0, failed: [], left: 0 };
    rememberLeft(drafts ?? [], also);
    let ids: string[] = [];
    let at = 0;
    try {
      ids = await idsOf(stop.signal);
      const body = action === 'set' ? changeOf(how, key, value) : action === 'trash' ? { detach } : {};
      for (; at < ids.length && !stop.signal.aborted; at += CHUNK) {
        const part = await bulk(collection.id, { action, ids: ids.slice(at, at + CHUNK), ...body, ...(!at && also.size ? { with: [...also] } : {}) });
        out.done += part.done;
        for (const { id, ok, error: why } of part.results) if (!ok) out.failed.push({ id, title: titleOf(source, id), message: why?.message ?? 'It was refused.' });
        for (const { id, ok, error: why } of part.with ?? []) {
          if (ok) out.also++;
          else out.failed.push({ id, title: drafts?.find((d) => d.id === id)?.title ?? 'A draft', message: why?.message ?? 'It was refused.' });
        }
        tell(Math.min(at + CHUNK, ids.length));
      }
    } catch (cause) {
      if (!stop.signal.aborted) fail(messageOf(cause));
    }
    out.left = Math.max(0, ids.length - at);
    abort.current = null;
    tell(undefined);
    // Nothing happened yet, so the question can stay.
    if (out.done || out.failed.length || stop.signal.aborted) end(out);
  }
  const finish = () => (outcome ? done() : close());
  return (
    <Dialog title={outcome ? 'Done' : action === 'set' ? `Change a field of ${items}` : `${name}: ${items}?`} onDismiss={() => progress === undefined && finish()}>
      {outcome ? (
        <>
          <p role="status">
            {outcome.done.toLocaleString()} {BULK[action].done}{outcome.also > 0 && `, with ${outcome.also} more ${outcome.also === 1 ? 'draft' : 'drafts'}`}.
            {outcome.failed.length > 0 && ` ${outcome.failed.length.toLocaleString()} could not be.`}
            {outcome.left > 0 && ` ${outcome.left.toLocaleString()} left as they were.`}
          </p>
          {outcome.failed.length > 0 && (
            <ul class="referrers">
              {outcome.failed.slice(0, 50).map((f) => <li key={f.id}><a href={drafts?.some((d) => d.id === f.id && d.kind !== 'item') ? `?page=${encodeURIComponent(f.id)}` : itemUrl(f.id)} target="_blank">{f.title}</a> <small>{f.message}</small></li>)}
            </ul>
          )}
          {outcome.failed.length > 50 && <p>And {outcome.failed.length - 50} more.</p>}
          {error && <p class="field-error" role="alert">{error}</p>}
          <div class="confirm-actions"><Button variant="primary" onClick={finish}>Back to the list</Button></div>
        </>
      ) : progress !== undefined ? (
        <>
          <p role="status">{doing} {progress.toLocaleString()} of {count.toLocaleString()}…</p>
          <progress aria-label={doing} value={progress} max={count} />
          <div class="confirm-actions"><Button onClick={() => abort.current?.abort()}>Stop</Button></div>
        </>
      ) : (
        <>
          {action === 'set' ? (
            <div class="stack">
              <label>
                Field
                <Select value={key} onChange={(e) => {
                  setKey(e.currentTarget.value);
                  setValue(undefined);
                }}>
                  <option value="">Choose a field</option>
                  {collection.fields.filter((f) => !f.options.unique && f.type !== 'richtext' && f.type !== 'repeater' && f.type !== 'json').map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
                </Select>
              </label>
              {several && (
                <label>
                  What to do
                  <Select value={how} onChange={(e) => setHow(e.currentTarget.value as How)}>
                    <option value="add">Add to what is there</option>
                    <option value="remove">Remove from what is there</option>
                    <option value="set">Replace everything that is there</option>
                  </Select>
                </label>
              )}
              {field && (
                <FieldControl
                  key={key} field={{ ...field, required: false, help: '' }} path={key} value={value} onChange={setValue}
                  form={{
                    siteId, names: { refs, media }, readOnly: false, problem: () => undefined,
                    learn: (found) => {
                      if (found.refs) setRefs(new Map([...refs, ...found.refs.map((r) => [r.id, r] as const)]));
                      if (found.media) setMedia(new Map([...media, ...found.media.map((m) => [m.id, m] as const)]));
                    },
                  }}
                />
              )}
              {field && <p>{isEmpty(value) ? (how === 'set' ? `${field.name} is emptied in the drafts of ${items}.` : 'Nothing is chosen yet.')
                : how === 'set' && several ? `The drafts of ${items} lose what they have in ${field.name} now.` : `The drafts of ${items} change.`} The site changes when you publish them, and the history of each item keeps it as it was.</p>}
            </div>
          ) : <p>{QUESTIONS[action](count)}</p>}
          {!drafts ? <p role="status">Looking for drafts that they name…</p> : <AlsoDrafts drafts={drafts} chosen={also} choose={choose} going={known.current ?? undefined} />}
          {action === 'trash' && (
            <label class="check">
              <input type="checkbox" checked={detach} onChange={(e) => setDetach(e.currentTarget.checked)} />
              <span>Also those that other items point at<small>The references are taken out there. Otherwise they are left, and you see which.</small></span>
            </label>
          )}
          {error && <p class="field-error" role="alert">{error}</p>}
          <div class="confirm-actions">
            <Button onClick={close}>Cancel</Button>
            <Button variant={danger ? 'danger' : 'primary'} disabled={!drafts || (action === 'set' && !(key && changeOf(how, key, value)))} onClick={() => void run()}>{action === 'set' ? 'Change it' : also.size ? `Publish all ${(count + also.size).toLocaleString()}` : name}</Button>
          </div>
        </>
      )}
    </Dialog>
  );
}

function titleOf(source: RowSource, id: string): string {
  for (let i = 0; i < (source.total ?? 0); i++) {
    const row = source.row(i);
    if (row?.id === id) return row.title;
  }
  return 'An item further down';
}
