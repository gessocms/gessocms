import { useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Dialog, Select } from '../ui/controls';
import { bulk } from './api';
import { FieldControl } from './FieldControl';
import { countText, isEmpty, itemUrl, type Choice, type Collection, type Data, type Value } from './model';
import type { MediaItem } from '../media/api';
import type { RowSource } from './rows';
import { BULK, chosenCount, type BulkAction, type Selection } from './table';

/** The most the server takes at once. */
const CHUNK = 200;

interface Outcome {
  done: number;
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
const HOW: [How, string, string][] = [
  ['add', 'Add', 'What is there stays.'],
  ['remove', 'Remove', 'Only these are taken out.'],
  ['set', 'Replace', 'Everything that is there goes.'],
];

/** What a change of one field sends. Without a value, only `set` does something: it empties the field. */
export function changeOf(how: How, key: string, value: Value | undefined): { set?: Data; unset?: string[]; add?: Data; remove?: Data } | undefined {
  if (isEmpty(value)) return how === 'set' ? { unset: [key] } : undefined;
  return { [how]: { [key]: value! } };
}

/** What will happen, said before it does. */
function consequence(how: How, name: string, items: string, empty: boolean): string {
  if (how === 'set') return empty ? `${name} is emptied in the drafts of ${items}.` : `This replaces whatever the drafts of ${items} have in ${name} now.`;
  if (empty) return how === 'add' ? 'Choose what to add.' : 'Choose what to take out.';
  return how === 'add' ? `The drafts of ${items} get this beside what they have in ${name}.` : `The drafts of ${items} lose this from ${name}. The rest stays.`;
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
  const abort = useRef<AbortController | null>(null);
  const field = collection.fields.find((f) => f.key === key);
  const [chosenHow, setHow] = useState<How>('add');
  const several = !!field && (field.type === 'multiref' || field.type === 'gallery' || (field.type === 'select' && !!field.options.multiple));
  const how = several ? chosenHow : 'set';
  const danger = action === 'trash' || action === 'delete';

  async function run() {
    const stop = (abort.current = new AbortController());
    tell(0);
    fail('');
    const out: Outcome = { done: 0, failed: [], left: 0 };
    let ids: string[] = [];
    let at = 0;
    try {
      ids = selection.all ? (await source.idsOf(0, Infinity, stop.signal)).filter((id) => !selection.ids.has(id)) : [...selection.ids];
      const body = action === 'set' ? changeOf(how, key, value) : action === 'trash' ? { detach } : {};
      for (; at < ids.length && !stop.signal.aborted; at += CHUNK) {
        const part = await bulk(collection.id, { action, ids: ids.slice(at, at + CHUNK), ...body });
        out.done += part.done;
        for (const { id, ok, error: why } of part.results) if (!ok) out.failed.push({ id, title: titleOf(source, id), message: why?.message ?? 'It was refused.' });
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
            {outcome.done.toLocaleString()} {BULK[action].done}.
            {outcome.failed.length > 0 && ` ${outcome.failed.length.toLocaleString()} could not be.`}
            {outcome.left > 0 && ` ${outcome.left.toLocaleString()} left as they were.`}
          </p>
          {outcome.failed.length > 0 && (
            <ul class="referrers">
              {outcome.failed.slice(0, 50).map((f) => <li key={f.id}><a href={itemUrl(f.id)} target="_blank">{f.title}</a> <small>{f.message}</small></li>)}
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
                <fieldset class="bulk-how">
                  <legend class="sr-only">What to do with {field.name}</legend>
                  {HOW.map(([id, label, help]) => (
                    <label class="check" key={id}>
                      <input type="radio" name="how" checked={how === id} onChange={() => setHow(id)} />
                      <span>{label}<small>{help}</small></span>
                    </label>
                  ))}
                </fieldset>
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
              {field && <p>{consequence(how, field.name, items, isEmpty(value))} The site changes when you publish them, and the history of each item keeps it as it was.</p>}
            </div>
          ) : <p>{QUESTIONS[action](count)}</p>}
          {action === 'trash' && (
            <label class="check">
              <input type="checkbox" checked={detach} onChange={(e) => setDetach(e.currentTarget.checked)} />
              <span>Also those that other items point at<small>The references are taken out there. Otherwise they are left, and you see which.</small></span>
            </label>
          )}
          {error && <p class="field-error" role="alert">{error}</p>}
          <div class="confirm-actions">
            <Button onClick={close}>Cancel</Button>
            <Button variant={danger ? 'danger' : 'primary'} disabled={action === 'set' && !(key && changeOf(how, key, value))} onClick={() => void run()}>{action === 'set' ? 'Change it' : name}</Button>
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
