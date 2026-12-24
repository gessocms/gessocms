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
import { t } from '../words';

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
                  {src ? <img src={src} alt="" loading="lazy" /> : <em>{t('collections.ItemPanels.no_image')}</em>}
                </figure>
              ))}
            </div>
          ) : (
            <p>
              {!detail.before && <em class="sr-only">{t('collections.ItemPanels.was_empty')} </em>}
              {shorten(textDiff(detail.before, detail.after)).map((part, i) =>
                part.kind === 'was' ? <del key={i}>{part.text}</del> : part.kind === 'now' ? <ins key={i}>{part.text}</ins> : part.text,
              )}
              {!detail.after && <em class="muted"> {t('collections.ItemPanels.now_empty')}</em>}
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
  if (error) return <p class="muted">{t('collections.ItemPanels.couldnt_check_the_finished_page')}</p>;
  if (!page) return <p role="status">{t('collections.ItemPanels.checking_the_finished_page')}</p>;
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
    <Dialog title={doc.live ? t('collections.ItemPanels.changes_to_this', { one }) : publisher ? t('collections.ItemPanels.publish_this', { one }) : t('collections.ItemPanels.this_is_a_draft', { one })} class="item-review" onDismiss={() => !busy && mayClose() && close()}>
      {error && <LoadError retry={() => retry((n) => n + 1)}>{error}</LoadError>}
      {!saved && !error && <p role="status">{t('collections.ItemPanels.saving_the_last_edits')}</p>}
      {saved && state && (
        <>
          {problems.length > 0 && (
            <section class="item-problems">
              <h3>{t('collections.ItemPanels.to_do_before_it_can')}</h3>
              <ul>{problems.map((p) => <li key={p.field + p.code}><strong>{propName(collection.fields, p.field.split('[')[0])}</strong> {p.message}</li>)}</ul>
            </section>
          )}
          {doc.live
            ? details.length
              ? <details open={state.can_approve || state.can_request_changes || details.length < 6}>
                <summary>{t('collections.ItemPanels.since_it_was_published', { count: details.length, value: details.length === 1 ? t('collections.ItemPanels.change') : t('collections.ItemPanels.changes') })}</summary>
                <Differences details={details} before={t('collections.ItemPanels.live_now')} after={t('collections.ItemPanels.this_draft')} />
              </details>
              : <p>{t('collections.ItemPanels.the_draft_is_the_same')}</p>
            : <p>{t('collections.ItemPanels.nobody_can_see_it_yet', { value: collection.route !== null ? t('collections.ItemPanels.and_into_every_list_that') : '' })}</p>}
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
            <Button disabled={busy} onClick={() => mayClose() && close()}>{t('collections.ItemPanels.close')}</Button>
            {ready && doc.state !== 'published' && <Button disabled={busy || stopped} onClick={schedule}>{t('collections.ItemPanels.schedule')}</Button>}
            {ready && doc.state !== 'published' && <Button variant="primary" disabled={busy || stopped} onClick={() => {
              settled();
              publish([...also]);
            }}>{also.size ? t('collections.ItemPanels.publish_all', { value: also.size + 1 }) : doc.live ? t('collections.ItemPanels.publish_changes') : t('collections.ItemPanels.publish_now')}</Button>}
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
    <Dialog title={doc.live ? t('collections.ItemPanels.schedule_the_changes_to_this', { one }) : t('collections.ItemPanels.schedule_this', { one })} class="item-review" onDismiss={leave}>
      {error && <LoadError retry={reload}>{t('collections.ItemPanels.couldnt_load_the_schedule')}</LoadError>}
      {!state && !error && <p role="status">{t('collections.ItemPanels.loading_the_schedule')}</p>}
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
                ? t('collections.ItemPanels.goes_live', { title: doc.title || t('collections.ItemPanels.untitled'), publish_at: momentText(plan.publish_at), value: also.size ? t('collections.ItemPanels.with_more', { size: also.size }) : '' })
                : t('collections.ItemPanels.the_schedule_is_cancelled_the'));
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
  const titled = (r: VersionRow) => r.name || t('collections.ItemPanels.published');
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
    <Dialog title={t('collections.ItemPanels.history')} class="item-history" onDismiss={() => !busy && mayClose() && close()}>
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
            {t('collections.ItemPanels.keep_the_draft_as_it')}
            <Input value={name} maxLength={80} placeholder={t('collections.ItemPanels.name_of_this_version')} disabled={busy} onInput={(e) => setName(e.currentTarget.value)} {...errors.at('name')} />
          </label>
          <Button type="submit" disabled={busy || !name.trim()}>{t('collections.ItemPanels.keep')}</Button>
          {errors.note('name')}
          {errors.rest()}
        </form>
      )}
      {error && <LoadError retry={reload}>{t('collections.ItemPanels.couldnt_load_the_history')}</LoadError>}
      {!rows && !error && <p role="status">{t('collections.ItemPanels.loading_the_history')}</p>}
      {rows?.length === 0 && <p>{t('collections.ItemPanels.no_earlier_versions_yet_each')}</p>}
      {!!rows?.length && (
        <div class="history-body">
          <ul aria-label={t('collections.ItemPanels.versions')}>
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
            {!row && <p class="muted">{t('collections.ItemPanels.choose_a_version_to_see')}</p>}
            {row && !version && !problem && <p role="status">{t('collections.ItemPanels.comparing')}</p>}
            {row && version && (
              <>
                <p>{details.length ? t('collections.ItemPanels.since_then_changed', { count: details.length, value: details.length === 1 ? t('collections.ItemPanels.field_has') : t('collections.ItemPanels.fields_have') }) : t('collections.ItemPanels.the_draft_is_the_same_2')}</p>
                <Differences details={details} before={titled(row)} after={t('collections.ItemPanels.draft_now')} />
                {can('edit') && details.length > 0 && !item.gone && (
                  <div class="confirm-actions">
                    {can('delete') && !removing && <Button variant="ghost" disabled={busy} onClick={() => remove(true)}>{t('collections.ItemPanels.delete_this_version')}</Button>}
                    <Button variant="primary" disabled={busy} onClick={() => void act(
                      () => item.write((seen) => request(`${path}/${encodeURIComponent(row.id)}/restore`, { method: 'POST', body: seen })),
                      () => {
                        close();
                        announce(t('collections.ItemPanels.the_draft_is_as_in', { row: titled(row) }));
                      },
                    )}>{busy ? t('collections.ItemPanels.restoring') : t('collections.ItemPanels.restore_this_version')}</Button>
                  </div>
                )}
                {removing && (
                  <div class="confirm-actions">
                    <span>{t('collections.ItemPanels.delete_it_for_good')}</span>
                    <Button disabled={busy} onClick={() => remove(false)}>{t('collections.ItemPanels.keep_it')}</Button>
                    <Button variant="danger" disabled={busy} onClick={() => void act(
                      () => request(`${path}/${encodeURIComponent(row.id)}`, { method: 'DELETE' }),
                      () => {
                        choose(undefined);
                        reload();
                      },
                    )}>{t('collections.ItemPanels.delete')}</Button>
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
  if (error) return <Dialog title={t('collections.ItemPanels.comments')} onDismiss={close}><LoadError retry={reload}>{t('collections.ItemPanels.couldnt_open_the_comments')}</LoadError></Dialog>;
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
        hint: t('collections.ItemPanels.put_the_cursor_in_a'),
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
  const title = t('collections.ItemPanels.preview_of', { title: doc.title || one });
  const paged = template || collection.route;
  return (
    <Dialog title={t('collections.ItemPanels.preview')} class={paged ? 'item-preview' : ''} onDismiss={close}>
      {!paged ? (
        <>
          <p>
            {t('collections.ItemPanels.have_no_pages_of_their', { name: collection.name })}{' '}
            {can('manageSchema') && t('collections.ItemPanels.you_can_give_them_pages')}
          </p>
          {can('manageSchema') && <div class="confirm-actions"><a class="g-button g-button--primary" href={collectionUrl(collection.id, 'settings')} onClick={follow}>{t('collections.ItemPanels.open_the_settings')}</a></div>}
        </>
      ) : (
        <>
          <div class="preview-bar">
            <div class="view-toggle" role="group" aria-label={t('collections.ItemPanels.screen')}>
              <button type="button" aria-pressed={!phone} onClick={() => narrow(false)}>{t('collections.ItemPanels.desktop')}</button>
              <button type="button" aria-pressed={phone} onClick={() => narrow(true)}>{t('collections.ItemPanels.phone')}</button>
            </div>
            <span class="muted">{t('collections.ItemPanels.the_draft_as_it_will')}{!template && t('collections.ItemPanels.in_the_built_in_layout')}</span>
            {doc.live && doc.path && <a href={(site?.url?.replace(/\/$/, '') ?? '') + doc.path} target="_blank" rel="noopener">{t('collections.ItemPanels.view_the_live', { one })}</a>}
          </div>
          {error ? <p role="alert">{t('collections.ItemPanels.couldnt_open_the_preview', { error })}</p>
            : !ready ? <p role="status">{t('collections.ItemPanels.drawing_the_preview')}</p>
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
      announce({ text: t('collections.ItemPanels.is_back', { title: doc.title || t('collections.ItemPanels.untitled'), value: doc.live ? t('collections.ItemPanels.as_a_draft') : '' }) });
    }, (cause) => announce(messageOf(cause)));
  async function remove() {
    wait(true);
    fail('');
    try {
      const change = { siteId: collection.site_id, kind: 'item.delete' as const, targetId: item.id };
      const done = await withApproval('delete', change, (extra) => trashItem(item.id, used, extra).then(() => true));
      if (!done) return close();
      const text = t('collections.ItemPanels.is_in_the_trash', { title: doc.title || t('collections.ItemPanels.untitled') });
      // References that were taken out elsewhere do not come back by themselves.
      announce(used ? text : { text, action: { label: t('collections.ItemPanels.undo'), run: undo } });
      trashed();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('collections.ItemPanels.move_this_to_the_trash', { one })} onDismiss={() => busy || close()}>
      <p>{doc.live ? t('collections.ItemPanels.it_goes_off_the_site') : ''}{t('collections.ItemPanels.you_can_restore_it_from')}</p>
      {used && (
        <>
          <p>{referrers.length === 1 ? t('collections.ItemPanels.one_item_points') : t('collections.ItemPanels.items_point', { count: referrers.length })} {t('collections.ItemPanels.at_it_the_reference_is', { value: referrers.some((r) => r.live) ? t('collections.ItemPanels.also_on_the_site') : '' })}</p>
          <ul class="referrers">
            {referrers.slice(0, 12).map((r) => <li key={r.id + r.field}><a href={itemUrl(r.id)} target="_blank">{r.title}</a> <small>{r.collection} · {r.field}</small></li>)}
          </ul>
          {referrers.length > 12 && <p>{t('collections.ItemPanels.and_more', { value: referrers.length - 12 })}</p>}
        </>
      )}
      {unknown && <p class="muted">{t('collections.ItemPanels.couldnt_check_whether_other_items')}</p>}
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.ItemPanels.keep_it')}</Button>
        <Button variant="danger" disabled={busy || (!referrers && !unknown)} onClick={() => void remove()}>{t('collections.ItemPanels.move_to_trash')}</Button>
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
    <Dialog title={t('collections.ItemPanels.send_this_for_review', { collection: lower(singular(item.collection)) })} onDismiss={leave}>
      <form class="review-note" onSubmit={(event) => {
        event.preventDefault();
        fail('');
        void send(note.trim()).then((why) => why && fail(why));
      }}>
        <label for={id}>{t('collections.ItemPanels.note_for_the_reviewer')}</label>
        <textarea id={id} ref={input} class="g-input" rows={4} maxLength={2000} required value={note} readOnly={busy}
          placeholder={t('collections.ItemPanels.what_is_new_or_what')} onInput={(event) => write(event.currentTarget.value)} />
        {error && <p class="field-error" role="alert">{error}</p>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={leave}>{t('collections.ItemPanels.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy || !note.trim()}>{busy ? t('collections.ItemPanels.sending') : t('collections.ItemPanels.send_for_review')}</Button>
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
        announce(t('collections.ItemPanels.it_is_off_the_site'));
      }
      close();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('collections.ItemPanels.take_this_off_the_site', { one })} onDismiss={() => busy || close()}>
      <p>{t('collections.ItemPanels.visitors_no_longer_find_it')}</p>
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.ItemPanels.leave_it_on_the_site')}</Button>
        <Button variant="danger" disabled={busy} onClick={() => void run()}>{t('collections.ItemPanels.unpublish')}</Button>
      </div>
    </Dialog>
  );
}
