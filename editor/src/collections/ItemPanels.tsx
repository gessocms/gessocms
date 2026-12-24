import type { ComponentChildren } from 'preact';
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import type { Node } from '../state/types';
import { Button, Dialog } from '../ui/controls';
import { LoadError, useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { shorten, textDiff } from '../versions/textDiff';
import type { Detail } from '../versions/describe';
import { collectionsChanged, referrersOf, restoreItem, trashItem, unpublishItem } from './api';
import { History as Versions, type VersionRow } from '../versions/History';
import { history as words } from '../words/history';
import type { OpenItem } from './desk';
import { collectionUrl, itemUrl, lower, singular, type Content, type ItemDoc, type Names } from './model';
import { announce } from './notice';
import type { SiteInfo } from './SearchPanel';
import { describeItem, propName, wholeItem } from './words';
import './itemPanels.css';

export interface PanelProps {
  what: 'history' | 'preview' | 'comments' | 'trash' | 'unpublish' | 'note';
  thread?: string;
  item: OpenItem;
  site?: SiteInfo;
  /** The field that had the cursor last. */
  field: string;
  reveal: (field: string) => void;
  busy: boolean;
  /** Ask for a review. Gives the reason when that did not work. */
  send: (note: string) => Promise<string | undefined>;
  trashed: () => void;
  close: () => void;
}

export function ItemPanel(props: PanelProps) {
  switch (props.what) {
    case 'history': return <History {...props} />;
    case 'preview': return <Preview {...props} />;
    case 'comments': return <ItemComments {...props} />;
    case 'trash': return <Trash {...props} />;
    case 'unpublish': return <Unpublish {...props} />;
    case 'note': return <WithNote {...props} />;
  }
}

/** What is different, each change with what went and what came. */
export function Differences({ details, before, after, whole }: {
  details: Detail[];
  before: string;
  after: string;
  /** Show all of a long text, not only what is around a change. */
  whole?: boolean;
}) {
  return (
    <ol class="differences">
      {details.map((detail) => (
        <li key={detail.what}>
          <h4>{detail.what}</h4>
          {detail.image ? (
            <div class="two-images">
              {[detail.before, detail.after].map((src, i) => (
                <figure key={i}>
                  <figcaption>{i ? after : before}</figcaption>
                  {src ? <img src={src} alt="" loading="lazy" /> : <em>No image</em>}
                </figure>
              ))}
            </div>
          ) : (
            <p>
              {!detail.before && <em class="sr-only">Was empty. </em>}
              {(whole ? textDiff(detail.before, detail.after) : shorten(textDiff(detail.before, detail.after))).map((part, i) =>
                part.kind === 'was' ? <del key={i}>{part.text}</del> : part.kind === 'now' ? <ins key={i}>{part.text}</ins> : part.text,
              )}
              {!detail.after && <em class="muted"> Now empty.</em>}
            </p>
          )}
        </li>
      ))}
    </ol>
  );
}

const contentOf = ({ slug, data, seo }: Content): Content => ({ slug, data, seo });
const namesOf = (item: OpenItem): Names => ({ refs: item.refs, media: item.media });

/** Names of what the live version points at, which the draft may no longer do. */
function useNames(item: OpenItem, content: Content | null | undefined): Names {
  const [, draw] = useState(0);
  useEffect(() => {
    const missing = item.collection.fields.flatMap((f) => {
      const value = content?.data[f.key];
      return f.type === 'ref' || f.type === 'multiref' ? (Array.isArray(value) ? value : [value]).filter((v) => typeof v === 'string' && !item.refs.has(v)) : [];
    });
    if (!missing.length) return;
    const params = new URLSearchParams({ ids: missing.slice(0, 100).join(',') });
    void request<{ items: { id: string }[] }>(`/sites/${encodeURIComponent(item.collection.site_id)}/items?${params}`).then(
      ({ items }) => {
        item.learn({ refs: items as never });
        draw((n) => n + 1);
      },
      () => {},
    );
  }, [content]);
  return namesOf(item);
}

/** What the draft would change for visitors, for the panel that publishes it. */
export function ItemChanges({ item, children }: { item: OpenItem; children?: ComponentChildren }) {
  const { collection, doc } = item;
  const names = useNames(item, doc.live);
  if (!doc.live) return <p>{words.notLive}</p>;
  const details = describeItem(collection.fields, doc.live, contentOf(doc), names);
  if (!details.length) return <p>{words.same}</p>;
  return (
    <>
      <h3>{words.since(details.length)}</h3>
      <Differences details={details} before={words.now} after={words.draft} />
      {children && <div class="panel-actions">{children}</div>}
    </>
  );
}

/** The whole text as it was, with what became of its words. */
function Then({ item, before, after }: { item: OpenItem; before?: Content; after: Content }) {
  const names = useNames(item, after);
  useNames(item, before);
  const { fields } = item.collection;
  const details = wholeItem(fields, before ?? after, after, names);
  const same = before && details.every((detail) => detail.before === detail.after);
  return (
    <>
      {same && <p class="muted">{words.nothing}</p>}
      <Differences details={details} before={words.earlier} after={words.later} whole />
    </>
  );
}

function History({ item, close }: PanelProps) {
  const path = `/sites/${encodeURIComponent(item.collection.site_id)}/items/${encodeURIComponent(item.id)}/versions`;
  const at = (row: VersionRow) => `${path}/${encodeURIComponent(row.id)}`;
  const writer = can('edit') && !item.gone;
  return (
    <Versions<Content>
      rows={(signal) => request<{ versions: VersionRow[] }>(path, { signal }).then((r) => r.versions)}
      read={(row, signal) => request<ItemDoc>(at(row), { signal }).then((doc) => {
        item.learn(doc);
        return contentOf(doc);
      })}
      view={(before, after) => <Then item={item} before={before} after={after} />}
      now={item.content}
      restore={writer ? {
        label: words.restore,
        async run(row) {
          await item.write((seen) => request(at(row) + '/restore', { method: 'POST', body: seen }));
          close();
          announce(words.restored);
        },
      } : undefined}
      keep={writer ? async (name) => {
        await item.flush();
        await request(path, { method: 'POST', body: { name } });
      } : undefined}
      remove={can('delete') ? (row) => request(at(row), { method: 'DELETE' }) : undefined}
      close={close}
    />
  );
}

async function loadThreads(): Promise<typeof import('../pages/Threads').Threads> {
  const url = './comments.js';
  const mod: typeof import('../pages/Comments') = import.meta.env.DEV ? await import('../pages/Comments') : await import(/* @vite-ignore */ url);
  return mod.Threads;
}

function ItemComments({ item, thread, field, reveal, close }: PanelProps) {
  const { fields } = item.collection;
  const known = (key: string) => key.startsWith('$') || fields.some((f) => f.key === key);
  const label = (key: string) => (known(key) ? propName(fields, key) : undefined);
  const { value: Threads, error, reload } = useLoaded(loadThreads, []);
  if (error) return <Dialog title="Comments" onDismiss={close}><LoadError retry={reload}>Couldn’t open the comments.</LoadError></Dialog>;
  if (!Threads) return null;
  return (
    <Threads
      initialThread={thread}
      onClose={close}
      about={{
        url: `/api/editor/items/${encodeURIComponent(item.id)}/comments`,
        noun: lower(singular(item.collection)),
        part: 'field',
        selected: fields.some((f) => f.key === field) ? { id: field, label: label(field)! } : undefined,
        labelOf: label,
        reveal,
        save: () => item.flush(),
        hint: 'Put the cursor in a field to see its comments.',
      }}
    />
  );
}

function Preview({ item, site, close }: PanelProps) {
  const { collection, doc } = item;
  const [phone, narrow] = useState(false);
  const template = collection.template_page_id;
  /** The design, or nothing when the server draws the page in its own layout. */
  const [ready, show] = useState<{ root?: Node }>();
  const [error, fail] = useState('');
  useEffect(() => {
    item.flush()
      .catch(() => {})
      .then(() => (template ? request<{ root: Node }>(`/pages/${encodeURIComponent(template)}`) : {}))
      .then(show, (cause) => fail(messageOf(cause)));
  }, []);
  const one = lower(singular(collection));
  const title = `Preview of ${doc.title || one}`;
  const paged = template || collection.route;
  return (
    <Dialog title="Preview" class={paged ? 'item-preview' : ''} onDismiss={close}>
      {!paged ? (
        <>
          <p>
            {collection.name} have no pages of their own. They show up in lists and in other items.{' '}
            {can('manageSchema') && 'You can give them pages in the settings of the collection.'}
          </p>
          {can('manageSchema') && <div class="confirm-actions"><a class="g-button g-button--primary" href={collectionUrl(collection.id, 'settings')} onClick={follow}>Open the settings</a></div>}
        </>
      ) : (
        <>
          <div class="preview-bar">
            <div class="view-toggle" role="group" aria-label="Screen">
              <button type="button" aria-pressed={!phone} onClick={() => narrow(false)}>Desktop</button>
              <button type="button" aria-pressed={phone} onClick={() => narrow(true)}>Phone</button>
            </div>
            <span class="muted">The draft as it will look on the site{!template && ', in the built-in layout'}</span>
            {doc.live && doc.path && <a href={(site?.url?.replace(/\/$/, '') ?? '') + doc.path} target="_blank" rel="noopener">View the live {one}</a>}
          </div>
          {error ? <p role="alert">Couldn’t open the preview. {error}</p>
            : !ready ? <p role="status">Drawing the preview…</p>
            : <div class={phone ? 'preview-frame is-phone' : 'preview-frame'}>
              {template && ready.root ? <PagePreview pageId={template} root={ready.root} item={item.id} title={title} />
                : <iframe sandbox="" src={`/api/editor/items/${encodeURIComponent(item.id)}/preview`} title={title} />}
            </div>}
        </>
      )}
    </Dialog>
  );
}

function Trash({ item, trashed, close }: PanelProps) {
  const { collection, doc } = item;
  const one = lower(singular(collection));
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const { value: referrers, error: unknown } = useLoaded((signal) => (item.fresh ? Promise.resolve([]) : referrersOf(item.id, signal)), []);
  const used = !!referrers?.length;
  const undo = () =>
    void restoreItem(item.id).then(() => {
      collectionsChanged();
      announce({ text: `“${doc.title || 'Untitled'}” is back${doc.live ? ' as a draft' : ''}.` });
    }, (cause) => announce(messageOf(cause)));
  async function remove() {
    wait(true);
    fail('');
    try {
      const change = { siteId: collection.site_id, kind: 'item.delete' as const, targetId: item.id };
      const done = await withApproval('delete', change, (extra) => trashItem(item.id, used, extra).then(() => true));
      if (!done) return close();
      const text = `“${doc.title || 'Untitled'}” is in the trash.`;
      // References that were taken out elsewhere do not come back by themselves.
      announce(used ? text : { text, action: { label: 'Undo', run: undo } });
      trashed();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={`Move this ${one} to the trash?`} onDismiss={() => busy || close()}>
      <p>{doc.live ? 'It goes off the site at once. ' : ''}You can restore it from the trash.</p>
      {used && (
        <>
          <p>{referrers.length === 1 ? 'One item points' : `${referrers.length} items point`} at it. The reference is taken out there{referrers.some((r) => r.live) ? ', also on the site' : ''}:</p>
          <ul class="referrers">
            {referrers.slice(0, 12).map((r) => <li key={r.id + r.field}><a href={itemUrl(r.id)} target="_blank">{r.title}</a> <small>{r.collection} · {r.field}</small></li>)}
          </ul>
          {referrers.length > 12 && <p>And {referrers.length - 12} more.</p>}
        </>
      )}
      {unknown && <p class="muted">Couldn’t check whether other items point at it.</p>}
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>Keep it</Button>
        <Button variant="danger" disabled={busy || (!referrers && !unknown)} onClick={() => void remove()}>Move to trash</Button>
      </div>
    </Dialog>
  );
}

/** Tell whoever looks at the draft what to look for. */
function WithNote({ item, busy, send, close }: PanelProps) {
  const id = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  const [note, write] = useState('');
  const [error, fail] = useState('');
  const { mayClose } = useUnsaved(!!note.trim());
  const leave = () => void (!busy && mayClose() && close());
  // Before anybody can type.
  useLayoutEffect(() => input.current?.focus(), []);
  return (
    <Dialog title={`Send this ${lower(singular(item.collection))} for review`} onDismiss={leave}>
      <form class="review-note" onSubmit={(event) => {
        event.preventDefault();
        fail('');
        void send(note.trim()).then((why) => why && fail(why));
      }}>
        <label for={id}>Note for the reviewer</label>
        <textarea id={id} ref={input} class="g-input" rows={4} maxLength={2000} required value={note} readOnly={busy}
          placeholder="What is new, or what you are not sure about" onInput={(event) => write(event.currentTarget.value)} />
        {error && <p class="field-error" role="alert">{error}</p>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={leave}>Cancel</Button>
          <Button type="submit" variant="primary" disabled={busy || !note.trim()}>{busy ? 'Sending…' : 'Send for review'}</Button>
        </div>
      </form>
    </Dialog>
  );
}

function Unpublish({ item, close }: PanelProps) {
  const one = lower(singular(item.collection));
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  async function run() {
    wait(true);
    fail('');
    try {
      const change = { siteId: item.collection.site_id, kind: 'item.unpublish' as const, targetId: item.id };
      const done = await withApproval('publish', change, (extra) => unpublishItem(item.id, extra).then(() => true));
      if (done) {
        await item.reload();
        announce('It is off the site. The draft stays here.');
      }
      close();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={`Take this ${one} off the site?`} onDismiss={() => busy || close()}>
      <p>Visitors no longer find it, and lists stop showing it. The draft stays, and you can publish it again.</p>
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>Leave it on the site</Button>
        <Button variant="danger" disabled={busy} onClick={() => void run()}>Unpublish</Button>
      </div>
    </Dialog>
  );
}
