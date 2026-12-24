import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf, request, RequestError } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { Approval, isReady, type ApprovalState } from '../pages/Approval';
import { withApproval } from '../pages/approvals';
import { Schedule } from '../pages/Schedule';
import { can } from '../state/role';
import type { Node } from '../state/types';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { LoadError, useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { useUnsaved, useUnsavedInside } from '../ui/unsaved';
import { shorten, textDiff } from '../versions/textDiff';
import type { Detail } from '../versions/describe';
import { BeforePublishing, Look } from './BeforePublishing';
import { collectionsChanged, publishItem, referrersOf, restoreItem, trashItem, unpublishItem } from './api';
import { checkItem, chosenAtFirst, rememberLeft, worstOf, type Checks } from './checks';
import type { OpenItem } from './desk';
import { collectionUrl, itemUrl, lower, momentText, singular, type Content, type ItemDoc, type Names } from './model';
import { announce } from '../ui/notice';
import type { SiteInfo } from './SearchPanel';
import { describeItem, propName } from './words';
import './itemPanels.css';

export interface PanelProps {
  what: 'publish' | 'confirm' | 'schedule' | 'history' | 'preview' | 'comments' | 'trash' | 'unpublish' | 'note';
  thread?: string;
  /** What `confirm` and `schedule` ask about. */
  checks?: Checks;
  item: OpenItem;
  approval?: ApprovalState;
  setApproval: (next: ApprovalState) => void;
  site?: SiteInfo;
  /** The field that had the cursor last. */
  field: string;
  reveal: (field: string) => void;
  busy: boolean;
  wait: (busy: boolean) => void;
  /** With these drafts. */
  publish: (also: string[]) => void;
  /** Ask for a review. Gives the reason when that did not work. */
  send: (note: string) => Promise<string | undefined>;
  /** Choose a time instead. */
  schedule: () => void;
  published: (before: boolean) => void;
  refuse: (cause: unknown) => void;
  trashed: () => void;
  close: () => void;
}

export function ItemPanel(props: PanelProps) {
  switch (props.what) {
    case 'publish': return <Publishing {...props} />;
    case 'confirm': return (
      <BeforePublishing
        id={props.item.id} one={lower(singular(props.item.collection))} checks={props.checks!} live={!!props.item.doc.live}
        busy={props.busy} publish={props.publish} reveal={props.reveal} close={props.close}
      />
    );
    case 'schedule': return <Scheduling {...props} />;
    case 'history': return <History {...props} />;
    case 'preview': return <Preview {...props} />;
    case 'comments': return <ItemComments {...props} />;
    case 'trash': return <Trash {...props} />;
    case 'unpublish': return <Unpublish {...props} />;
    case 'note': return <WithNote {...props} />;
  }
}

/** What is different, each change with what went and what came. */
export function Differences({ details, before, after }: { details: Detail[]; before: string; after: string }) {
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
              {shorten(textDiff(detail.before, detail.after)).map((part, i) =>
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

/** The finished page as the server sees it, for the overview of a draft. */
export function Findings({ id, revision, chosen, choose, found }: {
  id: string;
  revision: number;
  chosen: ReadonlySet<string>;
  choose?: (next: Set<string>) => void;
  found?: (checks: Checks) => void;
}) {
  const { value: page, error } = useLoaded(
    (signal) => checkItem(id, signal).then((checks) => {
      choose?.(chosenAtFirst(checks.drafts));
      found?.(checks);
      return checks;
    }, (cause) => {
      // Nothing there to check. Publishing says why.
      if (cause instanceof RequestError && cause.status === 404) return null;
      throw cause;
    }),
    [id, revision],
  );
  if (page === null) return null;
  if (error) return <p class="muted">Couldn’t check the finished page.</p>;
  if (!page) return <p role="status">Checking the finished page…</p>;
  // Fields that stop it are named above, by the item itself.
  return <Look id={id} checks={page} chosen={chosen} choose={choose} blocking={false} />;
}

function Publishing({ item, approval, setApproval, busy, wait, publish, schedule, published, refuse, close }: PanelProps) {
  const { collection, doc } = item;
  const [state, setState] = useState(approval);
  const [error, fail] = useState('');
  const [saved, settle] = useState(false);
  const [also, choose] = useState<ReadonlySet<string>>(new Set());
  const [checks, setChecks] = useState<Checks>();
  const settled = () => checks && rememberLeft(checks.drafts, also);
  const { mayClose } = useUnsavedInside();
  const [attempt, retry] = useState(0);
  // Reviews and schedules are about exactly what the server has.
  useEffect(() => {
    let live = true;
    fail('');
    item.flush()
      .then(() => request<ApprovalState>(`/items/${encodeURIComponent(item.id)}/approval`))
      .then((next) => {
        if (!live) return;
        setState(next);
        setApproval(next);
        settle(true);
      }, (cause) => live && fail(messageOf(cause)));
    return () => {
      live = false;
    };
  }, [attempt]);
  const names = useNames(item, doc.live);
  const one = lower(singular(collection));
  const publisher = can('publish');
  const ready = publisher && !!state && isReady(state);
  const details = doc.live ? describeItem(collection.fields, doc.live, contentOf(doc), names) : [];
  const problems = doc.problems;
  const stopped = problems.length > 0 || worstOf(checks?.drafts ?? [], also) === 'stop';
  async function bypass(headers: Record<string, string>) {
    wait(true);
    settled();
    try {
      const before = !!item.doc.live;
      await publishItem(item.id, item.doc.revision, headers, [...also]);
      await item.reload();
      close();
      published(before);
    } catch (cause) {
      close();
      refuse(cause);
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={doc.live ? `Changes to this ${one}` : publisher ? `Publish this ${one}` : `This ${one} is a draft`} class="item-review" onDismiss={() => !busy && mayClose() && close()}>
      {error && <LoadError retry={() => retry((n) => n + 1)}>{error}</LoadError>}
      {!saved && !error && <p role="status">Saving the last edits…</p>}
      {saved && state && (
        <>
          {problems.length > 0 && (
            <section class="item-problems">
              <h3>To do before it can be published</h3>
              <ul>{problems.map((p) => <li key={p.field + p.code}><strong>{propName(collection.fields, p.field.split('[')[0])}</strong> {p.message}</li>)}</ul>
            </section>
          )}
          {doc.live
            ? details.length
              ? <details open={state.can_approve || state.can_request_changes || details.length < 6}>
                <summary>{details.length} {details.length === 1 ? 'change' : 'changes'} since it was published</summary>
                <Differences details={details} before="Live now" after="This draft" />
              </details>
              : <p>The draft is the same as what visitors see.</p>
            : <p>Nobody can see it yet. Publishing puts it on the site{collection.route !== null ? ' and into every list that shows it' : ''}.</p>}
          {doc.state !== 'published' && <Findings id={item.id} revision={doc.revision} chosen={also} choose={ready ? choose : undefined} found={setChecks} />}
          {(can('edit') || can('approve')) && (
            <Approval id={item.id} kind="item" value={state} busy={busy} wait={wait}
              update={(next) => {
                setState(next);
                setApproval(next);
              }}
              publish={publisher ? (headers) => void bypass(headers) : undefined} />
          )}
          <div class="confirm-actions">
            <Button disabled={busy} onClick={() => mayClose() && close()}>Close</Button>
            {ready && doc.state !== 'published' && <Button disabled={busy || stopped} onClick={schedule}>Schedule…</Button>}
            {ready && doc.state !== 'published' && <Button variant="primary" disabled={busy || stopped} onClick={() => {
              settled();
              publish([...also]);
            }}>{also.size ? `Publish all ${also.size + 1}` : doc.live ? 'Publish changes' : 'Publish now'}</Button>}
          </div>
        </>
      )}
    </Dialog>
  );
}

/** Choosing a time, straight from the menu beside Publish or from the notice of a plan. */
function Scheduling({ item, checks, busy, wait, reveal, close }: PanelProps) {
  const { collection, doc } = item;
  const [also, choose] = useState(() => chosenAtFirst(checks?.drafts));
  const { mayClose } = useUnsavedInside();
  const { value: state, error, reload } = useLoaded(
    (signal) => request<ApprovalState>(`/items/${encodeURIComponent(item.id)}/approval`, { signal }), [item.id, doc.revision]);
  const one = lower(singular(collection));
  const leave = () => void (!busy && mayClose() && close());
  return (
    <Dialog title={doc.live ? `Schedule the changes to this ${one}` : `Schedule this ${one}`} class="item-review" onDismiss={leave}>
      {error && <LoadError retry={reload}>Couldn’t load the schedule.</LoadError>}
      {!state && !error && <p role="status">Loading the schedule…</p>}
      {state && (
        <div class="schedule-form">
          <Schedule id={item.id} kind="item" revision={state.revision} busy={busy} wait={wait} also={also} direct={{
            refused: !!checks && (checks.findings.some((f) => f.level === 'stop') || worstOf(checks.drafts, also) === 'stop'),
            close: leave,
            more: checks && <Look id={item.id} checks={checks} chosen={also} choose={choose} brief reveal={(field) => {
              close();
              requestAnimationFrame(() => reveal(field));
            }} />,
            done: (plan) => {
              if (plan && checks) rememberLeft(checks.drafts, also);
              close();
              announce(plan
                ? `“${doc.title || 'Untitled'}” goes live ${momentText(plan.publish_at)}${also.size ? `, with ${also.size} more` : ''}.`
                : 'The schedule is cancelled. The draft stays as it is.');
            },
          }} />
        </div>
      )}
    </Dialog>
  );
}

interface VersionRow {
  id: string;
  /** Empty for what was kept by itself when it was published. */
  name: string;
  author: string | null;
  created_at: number;
}

function History({ item, close }: PanelProps) {
  const path = `/sites/${encodeURIComponent(item.collection.site_id)}/items/${encodeURIComponent(item.id)}/versions`;
  const { value: rows, error, reload } = useLoaded((signal) => request<{ versions: VersionRow[] }>(path, { signal }).then((r) => r.versions), []);
  const [chosen, choose] = useState<string>();
  const [version, setVersion] = useState<ItemDoc>();
  const [name, setName] = useState('');
  const [busy, wait] = useState(false);
  const [problem, fail] = useState('');
  const [removing, remove] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(!!name.trim());
  const names = useNames(item, version);
  const row = rows?.find((r) => r.id === chosen);
  const titled = (r: VersionRow) => r.name || 'Published';
  useEffect(() => {
    setVersion(undefined);
    remove(false);
    fail('');
    if (!chosen) return;
    const abort = new AbortController();
    request<ItemDoc>(`${path}/${encodeURIComponent(chosen)}`, { signal: abort.signal }).then(
      (doc) => {
        item.learn(doc);
        setVersion(doc);
      },
      (cause) => abort.signal.aborted || fail(messageOf(cause)),
    );
    return () => abort.abort();
  }, [chosen]);
  async function act(work: () => Promise<unknown>, after: () => void, refuse: (cause: unknown) => void = (cause) => fail(messageOf(cause))) {
    wait(true);
    fail('');
    errors.clear();
    try {
      await work();
      after();
    } catch (cause) {
      refuse(cause);
    } finally {
      wait(false);
    }
  }
  const details = version ? describeItem(item.collection.fields, contentOf(version), item.content, names).filter((d) => d.what !== 'Address') : [];
  return (
    <Dialog title="History" class="item-history" onDismiss={() => !busy && mayClose() && close()}>
      {can('edit') && !item.gone && (
        <form class="history-save" onSubmit={(event) => {
          event.preventDefault();
          void act(async () => {
            await item.flush();
            await request(path, { method: 'POST', body: { name: name.trim() } });
          }, () => {
            setName('');
            done();
            reload();
          }, errors.fail);
        }}>
          <label>
            Keep the draft as it is now
            <Input value={name} maxLength={80} placeholder="Name of this version" disabled={busy} onInput={(e) => setName(e.currentTarget.value)} {...errors.at('name')} />
          </label>
          <Button type="submit" disabled={busy || !name.trim()}>Keep</Button>
          {errors.note('name')}
          {errors.rest()}
        </form>
      )}
      {error && <LoadError retry={reload}>Couldn’t load the history.</LoadError>}
      {!rows && !error && <p role="status">Loading the history…</p>}
      {rows?.length === 0 && <p>No earlier versions yet. Each time this is published, a version is kept here.</p>}
      {!!rows?.length && (
        <div class="history-body">
          <ul aria-label="Versions">
            {rows.map((r) => (
              <li key={r.id}>
                <button type="button" aria-pressed={r.id === chosen} onClick={() => choose(r.id)}>
                  <strong>{titled(r)}</strong>
                  <small>{momentText(r.created_at)}{r.author && ` · ${r.author}`}</small>
                </button>
              </li>
            ))}
          </ul>
          <div aria-live="polite">
            {!row && <p class="muted">Choose a version to see what has changed since.</p>}
            {row && !version && !problem && <p role="status">Comparing…</p>}
            {row && version && (
              <>
                <p>{details.length ? `Since then, ${details.length} ${details.length === 1 ? 'field has' : 'fields have'} changed:` : 'The draft is the same as this version.'}</p>
                <Differences details={details} before={titled(row)} after="Draft now" />
                {can('edit') && details.length > 0 && !item.gone && (
                  <div class="confirm-actions">
                    {can('delete') && !removing && <Button variant="ghost" disabled={busy} onClick={() => remove(true)}>Delete this version</Button>}
                    <Button variant="primary" disabled={busy} onClick={() => void act(
                      () => item.write((seen) => request(`${path}/${encodeURIComponent(row.id)}/restore`, { method: 'POST', body: seen })),
                      () => {
                        close();
                        announce(`The draft is as in “${titled(row)}” again. Visitors see it once you publish.`);
                      },
                    )}>{busy ? 'Restoring…' : 'Restore this version'}</Button>
                  </div>
                )}
                {removing && (
                  <div class="confirm-actions">
                    <span>Delete it for good?</span>
                    <Button disabled={busy} onClick={() => remove(false)}>Keep it</Button>
                    <Button variant="danger" disabled={busy} onClick={() => void act(
                      () => request(`${path}/${encodeURIComponent(row.id)}`, { method: 'DELETE' }),
                      () => {
                        choose(undefined);
                        reload();
                      },
                    )}>Delete</Button>
                  </div>
                )}
              </>
            )}
            {problem && <p class="field-error" role="alert">{problem}</p>}
          </div>
        </div>
      )}
    </Dialog>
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
