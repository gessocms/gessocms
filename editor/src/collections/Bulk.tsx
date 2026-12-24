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
import { t } from '../words';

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
    <div class="bulk-bar" role="region" aria-label={t('collections.Bulk.chosen_items')}>
      <strong role="status">{t('collections.Bulk.chosen', { items })}</strong>
      <span>
        {actions.map((action) => <Button key={action} variant={action === 'trash' || action === 'delete' ? 'danger' : 'secondary'} onClick={() => ask(action)}>{BULK[action].name}</Button>)}
        <Button variant="ghost" onClick={clear}>{t('collections.Bulk.clear')}</Button>
      </span>
      {asking && <BulkDialog key={asking} action={asking} items={items} count={count} {...{ collection, siteId, selection, source }} close={() => ask(undefined)} done={() => {
        ask(undefined);
        done();
      }} />}
    </div>
  );
}

const QUESTIONS: Record<Exclude<BulkAction, 'set'>, (n: number) => string> = {
  publish: () => t('collections.Bulk.each_of_them_goes_on'),
  unpublish: () => t('collections.Bulk.they_leave_the_site_at'),
  trash: () => t('collections.Bulk.they_leave_the_site_at_2'),
  restore: () => t('collections.Bulk.they_come_back_as_drafts'),
  delete: (n) => t('collections.Bulk.deleted_for_good_with_versions', { value: n === 1 ? t('collections.Bulk.it_is') : t('collections.Bulk.they_are') }),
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
      fail(t('collections.Bulk.couldnt_check_whether_they_name'));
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
        for (const { id, ok, error: why } of part.results) if (!ok) out.failed.push({ id, title: titleOf(source, id), message: why?.message ?? t('collections.Bulk.it_was_refused') });
        for (const { id, ok, error: why } of part.with ?? []) {
          if (ok) out.also++;
          else out.failed.push({ id, title: drafts?.find((d) => d.id === id)?.title ?? t('collections.Bulk.a_draft'), message: why?.message ?? t('collections.Bulk.it_was_refused') });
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
    <Dialog title={outcome ? t('collections.Bulk.done') : action === 'set' ? t('collections.Bulk.change_a_field_of', { items }) : `${name}: ${items}?`} onDismiss={() => progress === undefined && finish()}>
      {outcome ? (
        <>
          <p role="status">
            {outcome.done.toLocaleString()} {BULK[action].done}{outcome.also > 0 && t('collections.Bulk.with_more', { also: outcome.also, value: outcome.also === 1 ? t('collections.Bulk.draft') : t('collections.Bulk.drafts') })}.
            {outcome.failed.length > 0 && t('collections.Bulk.could_not_be', { count: outcome.failed.length.toLocaleString() })}
            {outcome.left > 0 && t('collections.Bulk.left_as_they_were', { left: outcome.left.toLocaleString() })}
          </p>
          {outcome.failed.length > 0 && (
            <ul class="referrers">
              {outcome.failed.slice(0, 50).map((f) => <li key={f.id}><a href={drafts?.some((d) => d.id === f.id && d.kind !== 'item') ? `?page=${encodeURIComponent(f.id)}` : itemUrl(f.id)} target="_blank">{f.title}</a> <small>{f.message}</small></li>)}
            </ul>
          )}
          {outcome.failed.length > 50 && <p>{t('collections.Bulk.and_more', { value: outcome.failed.length - 50 })}</p>}
          {error && <p class="field-error" role="alert">{error}</p>}
          <div class="confirm-actions"><Button variant="primary" onClick={finish}>{t('collections.Bulk.back_to_the_list')}</Button></div>
        </>
      ) : progress !== undefined ? (
        <>
          <p role="status">{t('collections.Bulk.of', { doing, progress: progress.toLocaleString(), count: count.toLocaleString() })}</p>
          <progress aria-label={doing} value={progress} max={count} />
          <div class="confirm-actions"><Button onClick={() => abort.current?.abort()}>{t('collections.Bulk.stop')}</Button></div>
        </>
      ) : (
        <>
          {action === 'set' ? (
            <div class="stack">
              <label>
                {t('collections.Bulk.field')}
                <Select value={key} onChange={(e) => {
                  setKey(e.currentTarget.value);
                  setValue(undefined);
                }}>
                  <option value="">{t('collections.Bulk.choose_a_field')}</option>
                  {collection.fields.filter((f) => !f.options.unique && f.type !== 'richtext' && f.type !== 'repeater' && f.type !== 'json').map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
                </Select>
              </label>
              {several && (
                <label>
                  {t('collections.Bulk.what_to_do')}
                  <Select value={how} onChange={(e) => setHow(e.currentTarget.value as How)}>
                    <option value="add">{t('collections.Bulk.add_to_what_is_there')}</option>
                    <option value="remove">{t('collections.Bulk.remove_from_what_is_there')}</option>
                    <option value="set">{t('collections.Bulk.replace_everything_that_is_there')}</option>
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
              {field && <p>{isEmpty(value) ? (how === 'set' ? t('collections.Bulk.is_emptied_in_the_drafts', { name: field.name, items }) : t('collections.Bulk.nothing_is_chosen_yet'))
                : how === 'set' && several ? t('collections.Bulk.the_drafts_of_lose_what', { items, name: field.name }) : t('collections.Bulk.the_drafts_of_change', { items })} {t('collections.Bulk.the_site_changes_when_you')}</p>}
            </div>
          ) : <p>{QUESTIONS[action](count)}</p>}
          {!drafts ? <p role="status">{t('collections.Bulk.looking_for_drafts_that_they')}</p> : <AlsoDrafts drafts={drafts} chosen={also} choose={choose} going={known.current ?? undefined} />}
          {action === 'trash' && (
            <label class="check">
              <input type="checkbox" checked={detach} onChange={(e) => setDetach(e.currentTarget.checked)} />
              <span>{t('collections.Bulk.also_those_that_other_items')}<small>{t('collections.Bulk.the_references_are_taken_out')}</small></span>
            </label>
          )}
          {error && <p class="field-error" role="alert">{error}</p>}
          <div class="confirm-actions">
            <Button onClick={close}>{t('collections.Bulk.cancel')}</Button>
            <Button variant={danger ? 'danger' : 'primary'} disabled={!drafts || (action === 'set' && !(key && changeOf(how, key, value)))} onClick={() => void run()}>{action === 'set' ? t('collections.Bulk.change_it') : also.size ? t('collections.Bulk.publish_all', { value: (count + also.size).toLocaleString() }) : name}</Button>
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
  return t('collections.Bulk.an_item_further_down');
}
