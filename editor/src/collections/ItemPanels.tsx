import type { ComponentChildren } from 'preact';
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { Against, wordsOf, type Decided, type Side } from '../pages/Against';
import { withApproval } from '../pages/approvals';
import { Ask, NOBODY, type Asked, type Person } from '../publish/Ask';
import type { Planned } from '../publish/checks';
import { endsPlan, plannedMeanwhile } from '../publish/plan';
import { can } from '../state/role';
import { asLive } from '../state/standing';
import type { Node } from '../state/types';
import { Button, Dialog } from '../ui/controls';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { follow, go } from '../ui/route';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { shorten, textDiff } from '../versions/textDiff';
import { gistOfDetails, type Detail } from '../versions/describe';
import { collectionsChanged, referrersOf, restoreItem, trashItem, unpublishItem } from './api';
import { History as Versions, partOf, type Rows, type VersionRow } from '../versions/History';
import type { OpenItem } from './desk';
import { collectionUrl, itemUrl, lower, singular, type Content, type ItemDoc, type Names } from './model';
import { announce } from '../ui/notice';
import type { SiteInfo } from './SearchPanel';
import { describeItem, fieldsThatDiffer, propName, wholeItem } from './words';
import './itemPanels.css';
import { t } from '../words';

export interface PanelProps {
  what: 'history' | 'preview' | 'comments' | 'trash' | 'unpublish' | 'note';
  thread?: string;
  item: OpenItem;
  site?: SiteInfo;
  /** The field that had the cursor last. */
  field: string;
  reveal: (field: string) => void;
  busy: boolean;
  /** The date it is planned for. Taking it away ends that. */
  plan?: Planned;
  /** Whom somebody can ask for a review. */
  people?: Person[];
  /** Ask for a review. Gives the reason when that did not work. */
  send: (note: string, asked: Asked) => Promise<string | undefined>;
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
                  {src ? <img src={src} alt="" loading="lazy" /> : <em>{t('collections.ItemPanels.no_image')}</em>}
                </figure>
              ))}
            </div>
          ) : (
            <p>
              {!detail.before && <em class="sr-only">{t('collections.ItemPanels.was_empty')} </em>}
              {(whole ? textDiff(detail.before, detail.after) : shorten(textDiff(detail.before, detail.after))).map((part, i) =>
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

/** The same in one line. Empty for what visitors do not see yet. */
export const gistOfItem = ({ collection, doc }: OpenItem): string =>
  doc.live ? gistOfDetails(describeItem(collection.fields, doc.live, contentOf(doc))) : '';

/** What the draft would change for visitors, and what is new since somebody approved it. */
export function ItemChanges({ item, children }: { item: OpenItem; children?: ComponentChildren }) {
  const { doc } = item;
  // Without an answer there is nothing more to choose.
  const { value, error } = useLoaded<((Content & Decided) | null)[]>(
    (signal) => Promise.all(['looked', 'approved'].map((what) => request<(Content & Decided) | null>(`/items/${encodeURIComponent(item.id)}/${what}`, { signal }))), [item.id, doc.revision]);
  if (!value && !error) return <Skeleton label={t('versions.history.loading')} />;
  const [looked, approved] = value ?? [];
  const from = { live: doc.live, looked, approved };
  return (
    <Against live={!!doc.live} looked={looked} approved={approved}>
      {(side) => (from[side] ? <Since key={side} item={item} from={from[side]} side={side}>{children}</Since> : <p>{t('versions.history.notLive')}</p>)}
    </Against>
  );
}

function Since({ item, from, side, children }: { item: OpenItem; from: Content; side: Side; children?: ComponentChildren }) {
  const names = useNames(item, from);
  const details = describeItem(item.collection.fields, from, contentOf(item.doc), names);
  const words = wordsOf(side);
  if (!details.length) return <p>{words.same}</p>;
  return (
    <>
      <h3>{words.title(details.length)}</h3>
      <Differences details={details} before={words.before} after={t('versions.history.draft')} />
      {children && side === 'live' && <div class="panel-actions">{children}</div>}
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
      {same && <p class="muted">{t('versions.history.nothing')}</p>}
      <Differences details={details} before={t('versions.history.earlier')} after={t('versions.history.later')} whole />
    </>
  );
}

function History({ item, close }: PanelProps) {
  const path = `/sites/${encodeURIComponent(item.collection.site_id)}/items/${encodeURIComponent(item.id)}/versions`;
  const at = (row: VersionRow) => `${path}/${encodeURIComponent(row.id)}`;
  const writer = can('edit') && !item.gone;
  return (
    <Versions<Content>
      rows={(signal, after) => request<Rows>(partOf(path, after), { signal })}
      read={(row, signal) => request<ItemDoc>(at(row), { signal }).then((doc) => {
        item.learn(doc);
        return contentOf(doc);
      })}
      view={(before, after) => <Then item={item} before={before} after={after} />}
      gist={(before, after) => gistOfDetails(describeItem(item.collection.fields, before, after))}
      now={item.content}
      live={item.standing?.public}
      hint={t('versions.history.restoreDraft')}
      restore={writer ? {
        label: t('versions.history.restore'),
        async run(row, only) {
          let live = false;
          await item.write(async (seen) => {
            const doc = await request<ItemDoc>(at(row) + '/restore', { method: 'POST', body: { ...seen, only } });
            live = asLive(doc.standing);
            return doc;
          });
          close();
          announce(live ? t('versions.history.restoredLive') : only ? t('versions.history.picks.fieldsDone') : t('versions.history.restored'));
        },
      } : undefined}
      picks={{
        of: (then, now) => fieldsThatDiffer(item.collection.fields, then, now, namesOf(item)).map(([id, detail]) => ({ id, title: detail.what, said: gistOfDetails([detail]) })),
        label: (count) => t('versions.history.picks.fields', { count }),
      }}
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
            {doc.live && doc.path && <a href={(site?.open.replace(/\/$/, '') ?? '') + doc.path} target="_blank" rel="noopener">{t('collections.ItemPanels.view_the_live', { one })}</a>}
          </div>
          {error ? <Problem>{t('collections.ItemPanels.couldnt_open_the_preview', { error })}</Problem>
            : !ready ? <p role="status">{t('collections.ItemPanels.drawing_the_preview')}</p>
            : <div class={phone ? 'preview-frame is-phone' : 'preview-frame'}>
              {template && ready.root ? <PagePreview pageId={template} root={ready.root} item={item.id} closed={!!item.standing?.unreadBy} title={title} />
                : <iframe sandbox="" src={`/api/editor/items/${encodeURIComponent(item.id)}/preview`} title={title} />}
            </div>}
        </>
      )}
    </Dialog>
  );
}

function Trash({ item, plan: told, trashed, close }: PanelProps) {
  const [plan, learn] = useState(told);
  const { collection, doc } = item;
  const one = lower(singular(collection));
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const { value: referrers, error: unknown } = useLoaded((signal) => (item.fresh ? Promise.resolve([]) : referrersOf(item.id, signal)), []);
  const used = !!referrers?.length;
  const undo = () =>
    void restoreItem(item.id).then(() => {
      collectionsChanged();
      const title = doc.title || t('collections.ItemPanels.untitled');
      announce(!doc.live ? t('collections.ItemPanels.is_back', { title })
        : !can('publish') ? t('pages.Trash.is_back_as_a_draft', { title })
        : { text: t('collections.ItemPanels.is_back_as_a_draft', { title }), action: { label: t('collections.ItemPanels.publish_it_again'), run: () => void go(itemUrl(item.id) + '&review=1') } });
    }, (cause) => announce(messageOf(cause)));
  async function remove() {
    wait(true);
    fail('');
    try {
      const change = { siteId: collection.site_id, kind: 'item.delete' as const, targetId: item.id };
      const done = await withApproval('delete', change, (extra) => trashItem(item.id, used, plan?.publishAt, extra).then(() => true));
      if (!done) return close();
      const text = t('collections.ItemPanels.is_in_the_trash', { title: doc.title || t('collections.ItemPanels.untitled') });
      // References that were taken out elsewhere do not come back by themselves.
      announce(used ? text : { text, action: { label: t('collections.ItemPanels.undo'), run: undo } });
      trashed();
    } catch (cause) {
      const planned = plannedMeanwhile(cause);
      if (planned) learn(planned);
      else fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('collections.ItemPanels.move_this_to_the_trash', { one })} onDismiss={() => busy || close()}>
      <p>{doc.live ? t('collections.ItemPanels.it_goes_off_the_site') : ''}{t('collections.ItemPanels.you_can_restore_it_from')}</p>
      {plan && <p>{endsPlan(plan)}</p>}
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
      {error && <Problem>{error}</Problem>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.ItemPanels.keep_it')}</Button>
        <Button variant="danger" disabled={busy || (!referrers && !unknown)} onClick={() => void remove()}>{t('collections.ItemPanels.move_to_trash')}</Button>
      </div>
    </Dialog>
  );
}

/** Tell whoever looks at the draft what to look for, and choose who that is. */
function WithNote({ item, busy, people = [], send, close }: PanelProps) {
  const id = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  const [note, write] = useState('');
  const [asked, choose] = useState(NOBODY);
  const [error, fail] = useState('');
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(!!note.trim() || asked !== NOBODY);
  const leave = () => void (!busy && mayClose() && close());
  // Before anybody can type.
  useLayoutEffect(() => input.current?.focus(), []);
  return (
    <Dialog title={t('collections.ItemPanels.send_this_for_review', { collection: lower(singular(item.collection)) })} onDismiss={leave}>
      <form class="review-note" onSubmit={(event) => {
        event.preventDefault();
        fail('');
        void send(note.trim(), asked).then((why) => why && fail(why));
      }}>
        <Ask people={people} value={asked} set={choose} disabled={busy} errors={errors} />
        <label for={id}>{t('collections.ItemPanels.note_for_the_reviewer')}</label>
        <textarea id={id} ref={input} class="g-input" rows={4} maxLength={2000} value={note} readOnly={busy}
          placeholder={t('collections.ItemPanels.what_is_new_or_what')} onInput={(event) => write(event.currentTarget.value)} />
        {error && <Problem>{error}</Problem>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={leave}>{t('collections.ItemPanels.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy}>{busy ? t('collections.ItemPanels.sending') : t('collections.ItemPanels.send_for_review')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

function Unpublish({ item, plan: told, close }: PanelProps) {
  const [plan, learn] = useState(told);
  const one = lower(singular(item.collection));
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  async function run() {
    wait(true);
    fail('');
    try {
      const change = { siteId: item.collection.site_id, kind: 'item.unpublish' as const, targetId: item.id };
      const done = await withApproval('publish', change, (extra) => unpublishItem(item.id, plan?.publishAt, extra).then(() => true));
      if (done) {
        await item.reload();
        announce(t('collections.ItemPanels.it_is_off_the_site'));
      }
      close();
    } catch (cause) {
      const planned = plannedMeanwhile(cause);
      if (planned) learn(planned);
      else fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('collections.ItemPanels.take_this_off_the_site', { one })} onDismiss={() => busy || close()}>
      <p>{t('collections.ItemPanels.visitors_no_longer_find_it')}</p>
      {plan && <p>{endsPlan(plan)}</p>}
      {error && <Problem>{error}</Problem>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.ItemPanels.leave_it_on_the_site')}</Button>
        <Button variant="danger" disabled={busy} onClick={() => void run()}>{t('collections.ItemPanels.unpublish')}</Button>
      </div>
    </Dialog>
  );
}
