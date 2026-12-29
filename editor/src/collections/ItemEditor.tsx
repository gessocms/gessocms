import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import type { Status } from '../api/queue';
import { SaveStatus } from '../api/SaveStatus';
import { whoIsAt } from '../api/whereabouts';
import { isReady, lookAgain, mayGoAnyway, type ApprovalState } from '../pages/Approval';
import type { Asked } from '../publish/Ask';
import { begin } from '../publish/begin';
import { checksOf, type Checks } from '../publish/checks';
import { follows } from '../publish/plan';
import { useRound } from '../publish/round';
import { besideIt, stateLine, tone, waits } from '../publish/standing';
import { plannedText } from '../publish/siteZone';
import { knowZone } from '../publish/siteZone';
import type { Mending, Subject } from '../publish/subject';
import { putBack, tell, useOlder } from '../publish/went';
import { STATE } from '../pages/reviewStates';
import { describeMedia } from '../media/api';
import { readSite } from '../pages/liveApi';
import { isAhead, keepTime, stopped, type Plan } from '../pages/plans';
import { can, everywhere } from '../state/role';
import { releaseUrl } from '../publish/releases';
import { Button } from '../ui/controls';
import { hasLater, laterTitle, showLater } from '../publish/moreLater';
import { SHARE, sharePreview } from '../share/open';
import { LANGUAGES, showLanguages } from '../languages/open';
import { Menu } from '../ui/Menu';
import { follow as followLink, go, stay } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { AddressField, followsTitle, placeOfItem, useAddress } from './AddressField';
import { checkAddress, duplicateItem, getCollection, itemBackToLive, placeOf, publishItem, restoreItem, sendForReview, undoItemChange, type Place } from './api';
import { forget, openFresh, openItem, stuck, sweepItems, useItem, type OpenItem } from './desk';
import { FieldControl, TextArea, WritingHere, type FormContext } from './FieldControl';
import { AWAY, CALENDAR, COMMENT, EXPAND, EYE, Icon, LEFT, MORE, RIGHT } from './Icon';
import { newItemId } from './ids';
import { namesWriter } from './own';
import { OwnAuthor } from './OwnAuthor';
import { lastQuery, listUrl } from './lastList';
import {
  collectionUrl, isWide, itemUrl, lower, sinceText, singular, titleField, type Field, type ItemDoc, type Problem as ItemProblem, type Value,
} from './model';
import { announce } from '../ui/notice';
import { PublishedOn } from './PublishedOn';
import { SearchPanel, type SiteInfo } from './SearchPanel';
import { PUBLISHED_AT, SEO, SLUG } from './wire';
import { propName } from './words';
import { opened } from './opened';
import './item.css';
import { LoadError, Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { t } from '../words';

export { stuck, sweepItems };

/** A date this close counts as now, for the server too: no two clocks agree. */
const CLOCKS = 300_000;

type Panels = typeof import('./ItemPanels');
const loadPanels = (): Promise<Panels> => {
  const url = './itemPanels.js';
  return import.meta.env.DEV ? import('./ItemPanels') : import(/* @vite-ignore */ url);
};
type PanelView = typeof import('../publish/PagePanel').PublishPanel;
const loadPublish = async (): Promise<PanelView> => {
  const url = './publish.js';
  const mod: typeof import('../publish/PagePanel') = import.meta.env.DEV ? await import('../publish/PagePanel') : await import(/* @vite-ignore */ url);
  return mod.PublishPanel;
};
type BarView = typeof import('../publish/ReviewBar').ReviewBar;
const loadReviewBar = async (): Promise<BarView> => {
  const url = './reviewBar.js';
  const mod: typeof import('../publish/ReviewBar') = import.meta.env.DEV ? await import('../publish/ReviewBar') : await import(/* @vite-ignore */ url);
  return mod.ReviewBar;
};
type Shown = 'publish' | 'history' | 'preview' | 'comments' | 'trash' | 'unpublish' | 'note';

export function ItemEditor({ siteId, id, collectionId }: { siteId: string; id: string; collectionId?: string }) {
  const [item, open] = useState<OpenItem>();
  const [error, fail] = useState<unknown>();
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    fail(undefined);
    const opening = collectionId ? getCollection(collectionId).then((c) => openFresh(c, id)) : openItem(id);
    opening.then((found) => live && open(found), (cause) => live && fail(cause));
    void sweepItems();
    return () => {
      live = false;
    };
  }, [id, attempt]);
  if (error) {
    const missing = error instanceof RequestError && error.status === 404;
    return missing ? <Missing id={id} retry={() => retry((n) => n + 1)} /> : (
      <Screen><LoadError retry={() => retry((n) => n + 1)}>{t('collections.ItemEditor.couldnt_open_this_item')}</LoadError></Screen>
    );
  }
  return item ? <Desk key={item.id} siteId={siteId} item={item} /> : <Screen><Skeleton label={t('collections.ItemEditor.opening')} lines={5} /></Screen>;
}

function Missing({ id, retry }: { id: string; retry: () => void }) {
  const [error, fail] = useState('');
  async function restore() {
    try {
      await restoreItem(id);
      retry();
    } catch (cause) {
      fail(cause instanceof RequestError && cause.status === 404 ? t('collections.ItemEditor.it_was_deleted_for_good') : messageOf(cause));
    }
  }
  return (
    <Screen form title={t('collections.ItemEditor.this_item_is_not_here')} about={t('collections.ItemEditor.it_is_in_the_trash')}>
      {error && <Problem>{error}</Problem>}
      <p>
        {can('delete') && !error && <Button variant="primary" onClick={() => void restore()}>{t('collections.ItemEditor.look_in_the_trash_and')}</Button>}{' '}
        <Button onClick={() => go('?tab=Collections')}>{t('collections.ItemEditor.all_collections')}</Button>
      </p>
    </Screen>
  );
}

/** What stands between the draft and the site: reviews and plans. Read again after each save. */
function usePublishing(item: OpenItem, round: number) {
  const [moved, move] = useState(0);
  // Somebody else decides, or what was planned goes online.
  const at = useRef(0);
  useRound(item.id, () => {
    move((n) => n + 1);
    void item.pull();
  });
  const [approval, setApproval] = useState<ApprovalState>();
  const [plan, setPlan] = useState<Plan | null>(null);
  const first = useRef(true);
  useEffect(() => {
    if (item.fresh) return;
    const abort = new AbortController();
    const path = `/items/${encodeURIComponent(item.id)}`;
    const options = { signal: abort.signal };
    const timer = setTimeout(() => {
      first.current = false;
      void request<ApprovalState>(path + '/approval', options).then(setApproval, () => {});
      void request<Plan | null>(path + '/schedule', options).then(setPlan, () => {});
    }, first.current || at.current !== moved ? 0 : 1200);
    at.current = moved;
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [item, item.fresh, item.doc.revision, item.doc.state, round, moved]);
  // Where the server cannot say so at once, the plan is read again just after its time.
  useEffect(() => {
    const left = plan?.status === 'pending' ? Date.parse(plan.publish_at) - Date.now() + 5000 : NaN;
    if (!(left < 2 ** 31)) return;
    const timer = setTimeout(() => move((n) => n + 1), Math.max(left, 5000));
    return () => clearTimeout(timer);
  }, [plan]);
  return { approval, setApproval, plan, setPlan };
}

function Desk({ siteId, item }: { siteId: string; item: OpenItem }) {
  useItem(item);
  const { collection, content, doc, queue } = item;
  const { fields } = collection;
  const readOnly = !can('edit') || item.gone;
  const named = titleField(collection);
  const bigTitle = named && (named.type === 'text' || named.type === 'longtext') ? named : undefined;
  const title = named ? String(content.data[named.key] ?? '') : '';
  const called = title.trim() || doc.title || t('collections.ItemEditor.untitled_2', { collection: lower(singular(collection)) });
  const one = lower(singular(collection));

  const link = new URLSearchParams(location.search);
  const [panel, show] = useState<{ what: Shown; thread?: string; checks?: Checks; start?: 'day' | 'changes' } | undefined>(() =>
    link.get('comment') ? { what: 'comments', thread: link.get('comment')! } : link.has('review') && !(can('approve') && item.standing.review !== 'approved') ? { what: 'publish' } : undefined,
  );
  const [Panels, load] = useState<Panels>();
  const [PublishPanel, loadPanel] = useState<PanelView>();
  useEffect(() => {
    if (panel && (!Panels || (panel.what === 'publish' && !PublishPanel))) {
      Promise.all([loadPanels(), panel.what === 'publish' ? loadPublish() : undefined]).then(([mod, view]) => {
        load(() => mod);
        if (view) loadPanel(() => view);
      }, () => {
        show(undefined);
        announce(t('collections.ItemEditor.couldnt_open_this_check_your'));
      });
    }
  }, [panel]);
  /** The review of a colleague, below the text. */
  const [Bar, setBar] = useState<BarView>();
  const decide = () => void loadReviewBar().then((view) => setBar(() => view), () => announce(t('collections.ItemEditor.couldnt_open_this_check_your')));
  useEffect(() => {
    if (link.has('review') && !link.get('comment') && can('approve') && item.standing.review !== 'approved') decide();
  }, []);
  const { standing } = item;

  const [round, again] = useState(0);
  const { approval, setApproval, plan, setPlan } = usePublishing(item, round);
  const [strict, insist] = useState(false);
  const [refused, setRefused] = useState<ItemProblem[]>([]);
  const [busy, wait] = useState(false);
  const [site, setSite] = useState<SiteInfo>();
  const [place, setPlace] = useState<Place>();
  const [talks, setTalks] = useState<{ nodeId: string | null; status: string }[]>([]);
  const [field, setField] = useState('');
  // Whoever kept its address finds it only as long as the title leaves it alone.
  const isNew = !doc.live && !doc.first_published_at;
  const [follow, setFollow] = useState(() => isNew && followsTitle(content.slug, title));
  const [sending, setSending] = useState<Record<string, number>>({});
  const pictures = Object.values(sending).reduce((sum, n) => sum + n, 0);
  useUnsaved(pictures > 0, t('collections.ItemEditor.an_image_is_still_being'));

  useEffect(() => {
    document.title = `${called} · ${collection.name} · gesso.`;
  }, [called]);
  useEffect(() => {
    void readSite(siteId).then((s) => {
      knowZone(s.timeZone);
      setSite({ name: s.name, url: s.effectiveUrl ?? s.publicUrl, open: s.openUrl });
    }, () => {});
  }, [siteId]);
  // The search leads to the field that has the words.
  useEffect(() => {
    const field = new URLSearchParams(location.search).get('field');
    if (!field) return;
    stay(itemUrl(item.id));
    requestAnimationFrame(() => reveal(field));
  }, [item.id]);
  useEffect(() => opened(collection.id), [collection.id]);
  // Its address had to say which collection it goes into. Now the item says so itself.
  useEffect(() => {
    if (!item.fresh && new URLSearchParams(location.search).has('new')) stay(itemUrl(item.id));
  }, [item.fresh]);
  useEffect(() => {
    if (item.fresh) return;
    const abort = new AbortController();
    placeOf(collection.id, item.id, lastQuery(collection.id), abort.signal).then(setPlace, () => {});
    return () => abort.abort();
  }, [item.fresh, doc.state]);
  useEffect(() => {
    if (item.fresh) return;
    const abort = new AbortController();
    request<{ threads: typeof talks }>(`/items/${encodeURIComponent(item.id)}/comments`, { signal: abort.signal }).then(
      ({ threads }) => setTalks(threads.filter((thread) => thread.status === 'open')),
      () => {},
    );
    return () => abort.abort();
  }, [item.fresh, panel]);
  useAddress({
    collection: collection.id, item: item.id, title, slug: content.slug, follow: follow && isNew && !readOnly,
    set: (slug) => item.set(SLUG, slug),
  });

  const problems = refused.length ? refused : doc.problems;
  const problem = (path: string): string | undefined => {
    const rejected = queue.refusals.find((p) => p.field === path || '$' + p.field === path);
    if (rejected) return rejected.message;
    // While somebody writes, only what is wrong shows. What is missing waits until they want to publish.
    return problems.find((p) => p.field === path && (strict || p.code !== 'required'))?.message;
  };
  const set = (prop: string, value: Value | undefined, before?: string) => {
    if (refused.length) setRefused([]);
    item.set(prop, value, before);
  };
  const form: FormContext = {
    siteId,
    item: { id: item.id, collection: collection.id },
    names: { refs: item.refs, media: item.media },
    learn: (found) => item.learn(found),
    problem,
    readOnly,
    writers: (path) => whoIsAt(item.people, path).map(({ name, place = '' }) => ({ name, paragraph: Number(place.split('/')[1] ?? NaN) })),
    writes: (path, paragraph) => item.writes(path, paragraph),
    uploading: (path, count) => setSending((old) => ({ ...old, [path]: count })),
  };

  /** Bring a field on screen and put the cursor there. */
  function reveal(path: string) {
    const all = [...document.querySelectorAll<HTMLElement>('.item-body [data-field]')];
    const box = all.find((el) => el.dataset.field === path) ?? all.find((el) => el.dataset.field === path.split(/[[.]/)[0]);
    for (let fold = box?.closest('details'); fold; fold = fold.parentElement?.closest('details')) fold.open = true;
    box?.scrollIntoView({ block: 'center' });
    box?.querySelector<HTMLElement>('input, textarea, select, [contenteditable=true], .rt-opening, button')?.focus({ preventScroll: true });
  }

  const due = typeof content.seo.published_at === 'string' && Date.parse(content.seo.published_at) > Date.now() + CLOCKS
    ? content.seo.published_at : undefined;
  const subject: Subject = {
    due,
    kind: 'item', id: item.id, one, name: called, siteId,
    flush: () => item.flush(),
    async refresh() {
      await item.reload();
      again((n) => n + 1);
    },
    async publish(what, extra) {
      const done = await publishItem(item.id, what, extra).catch((cause: unknown) => {
        if (cause instanceof RequestError && cause.status === 409) void item.pull();
        throw cause;
      });
      await item.reload();
      insist(false);
      return done;
    },
    async backToLive() {
      tell(undefined);
      await backToLive();
    },
  };
  const older = useOlder(item.id);
  async function putOld() {
    if (busy || !older) return;
    wait(true);
    try {
      await putBack(older);
    } catch (cause) {
      announce(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  const mend: Mending = {
    site: collection.site_id,
    has: ({ fields: at = [] }) => at.length > 0,
    reveal: ({ fields: at = [] }) => reveal(at[0]!),
    picture({ code, fields: at = [] }) {
      if (code !== 'alt' || readOnly) return;
      const bare = fields.filter((f) => (f.type === 'image' || f.type === 'gallery') && at.includes(f.key))
        .flatMap((f) => [item.content.data[f.key] ?? []].flat() as string[]).map((id) => item.media.get(id)).find((file) => file?.kind === 'image' && !file.alt.trim());
      return bare && {
        src: bare.src,
        // It belongs to the file, wherever that is shown.
        save: async (alt) => item.learn({ media: [await describeMedia(bare.id, { alt })] }),
      };
    },
  };
  /** At once when there is nothing to decide. */
  async function publish(start?: 'day', approved = false) {
    if (busy) return;
    insist(true);
    if (item.untouched) return void reveal(named?.key ?? '');
    wait(true);
    try {
      await item.flush();
      if (item.doc.problems.length) return void requestAnimationFrame(() => reveal(item.doc.problems[0].field));
      if (start) return show({ what: 'publish', start });
      const checks = await begin(subject, (known) => show({ what: 'publish', checks: known }), approved);
      if (checks !== null) show({ what: 'publish', checks });
    } catch (cause) {
      refuse(cause);
    } finally {
      wait(false);
      again((n) => n + 1);
    }
  }
  async function backToLive() {
    try {
      let change: string | null = null;
      await item.write(async (seen) => {
        const { draft, changeId } = await itemBackToLive(item.id, seen);
        change = changeId;
        return draft;
      });
      show(undefined);
      insist(false);
      const undo = change && { label: t('collections.ItemPanels.undo'), run: () => void unback(change!) };
      announce({ text: t('versions.history.backDone'), action: undo || undefined });
    } catch (cause) {
      if (!queue.problem) announce(messageOf(cause));
    }
  }
  /** The server refuses it once something was written on top. The history has the changes all the same. */
  async function unback(change: string) {
    try {
      await item.write((seen) => undoItemChange(siteId, item.id, change, seen));
    } catch (cause) {
      announce(cause instanceof RequestError && cause.status === 409 ? t('versions.history.backLate') : messageOf(cause));
    }
  }
  async function keep(stopped: Plan) {
    if (busy) return;
    wait(true);
    try {
      await item.flush();
      const checks = await checksOf('item', item.id);
      // Whoever keeps the time sees first what others wrote.
      if (checks.waiting.length || checks.review) return void show({ what: 'publish', start: 'day' });
      const kept = await keepTime('item', item.id, stopped, checks.seen);
      setPlan(kept);
      tell({ what: 'planned', subject, at: kept.publish_at });
      await item.reload();
      // The button is gone with its notice. The new notice has one in its place.
      requestAnimationFrame(() => document.querySelector<HTMLElement>('.item-note button')?.focus());
    } catch (cause) {
      refuse(cause);
    } finally {
      wait(false);
    }
  }
  function refuse(cause: unknown) {
    const found = cause instanceof RequestError && Array.isArray(cause.body.problems) ? (cause.body.problems as ItemProblem[]) : [];
    if (found.length) {
      setRefused(found);
      requestAnimationFrame(() => reveal(found[0].field));
    } else if (cause instanceof RequestError && cause.status === 409) {
      void item.pull();
      announce(t('collections.ItemEditor.somebody_changed_it_a_moment'));
    } else if (!queue.problem) announce(messageOf(cause));
  }
  async function duplicate() {
    try {
      await item.flush();
      const copy = await duplicateItem(item.id);
      if (go(itemUrl(copy.id))) announce(t('collections.ItemEditor.this_is_a_copy_of', { called }));
    } catch (cause) {
      if (!queue.problem) announce(messageOf(cause));
    }
  }
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 's') {
        event.preventDefault();
        item.flush().then(() => item.say(t('collections.ItemEditor.everything_is_saved')), () => {});
      }
    };
    addEventListener('keydown', key);
    return () => removeEventListener('keydown', key);
  }, [item]);

  const publisher = can('publish');
  const adds = can('edit') && collection.adds !== false;
  const ready = !approval || isReady(approval);
  const deciding = !!approval && (approval.can_approve || approval.can_request_changes);
  const clean = !waits(standing);
  const schedules = !item.gone && publisher && ready && !clean;
  const sends = !item.gone && !(publisher && ready) && !deciding && approval?.can_submit && !clean;
  const anyway = publisher && !!approval && mayGoAnyway(approval);
  const look = () => show({ what: 'publish' });
  // The time comes for the text that was planned, and there is a newer one.
  const behind = plan?.current === false || !!standing.olderPlan;
  const visible = doc.live && doc.path ? (site?.open.replace(/\/$/, '') ?? '') + doc.path : undefined;
  // The button that published is gone, and with it the place of the keyboard.
  const seen = useRef<HTMLAnchorElement>(null);
  const waited = useRef('');
  useEffect(() => {
    if (!clean) waited.current = item.id;
    else if (waited.current === item.id && !panel && document.activeElement === document.body) {
      waited.current = '';
      seen.current?.focus({ preventScroll: true });
    }
  }, [clean, item.id, !panel]);
  const main = item.gone ? null
    : publisher && ready ? clean ? null : { label: busy ? t('publish.checking') : due ? t('publish.schedule') : t('publish.button'), run: () => void publish(), off: false }
    : deciding ? Bar ? null : { label: t('pages.review.look'), run: decide, off: false }
    : sends && anyway ? { label: t('publish.button'), run: look, off: false }
    : sends ? { label: t('pages.review.send'), run: () => void send(), off: busy }
    : approval && approval.status !== 'unenrolled' && !clean ? { label: STATE[approval.status], run: look, off: false }
    : null;
  /** Ask for a note once nothing keeps the draft from being sent, or the note would be for nothing. */
  async function askNote() {
    if (busy) return;
    insist(true);
    wait(true);
    try {
      await item.flush();
      const [first] = item.doc.problems;
      if (first) requestAnimationFrame(() => reveal(first.field));
      else show({ what: 'note' });
    } catch (cause) {
      if (!queue.problem) announce(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  /** Says what went wrong when somebody wrote a note, so that the note can stay. */
  async function send(note = '', asked?: Asked): Promise<string | undefined> {
    if (busy) return;
    insist(true);
    // A review stops the release that is planned. That is said there, before it happens.
    if (plan?.status === 'pending') return void show({ what: 'publish' });
    wait(true);
    try {
      await item.flush();
      if (item.doc.problems.length) {
        show(undefined);
        return void requestAnimationFrame(() => reveal(item.doc.problems[0].field));
      }
      setApproval(await sendForReview(item.id, note, asked));
      insist(false);
      show(undefined);
      // The button that opened the note is gone.
      if (asked) requestAnimationFrame(() => document.querySelector<HTMLElement>('.publish-split button')?.focus());
      announce({ text: t('collections.ItemEditor.is_sent_for_review_somebody', { called, note: note && t('collections.ItemEditor.with_your_note') }), action: { label: t('collections.ItemEditor.look_at_the_review'), run: look } });
    } catch (cause) {
      if (asked) return messageOf(cause);
      if (!queue.problem) announce(messageOf(cause));
    } finally {
      wait(false);
    }
  }

  function closePanel() {
    show(undefined);
    again((n) => n + 1);
    if (/[?&](comment|review)=/.test(location.search)) stay(itemUrl(item.id));
  }

  const others = item.people.filter(({ you }) => !you);
  const rest = fields.filter((f) => f !== bigTitle);
  const wide = rest.filter((f) => isWide(f.type) || (f.type === 'json' && f.key === 'parts'));
  const beside = wide.length ? rest.filter((f) => !wide.includes(f)) : [];
  const middle = wide.length ? wide : rest;
  const control = (f: (typeof fields)[number]) => {
    // Its groups decide what a location offers, so whoever works there cannot change them.
    const grouped = collection.chain === 'locations' && (f.key === 'groups' || f.key === 'region') && !everywhere();
    return (
      <FieldControl key={f.id} field={grouped ? { ...f, help: t('locations.Parts.set_by_head_office') } : f} path={f.key} value={content.data[f.key]} onChange={(value, before) => set(f.key, value, before)} form={grouped || doc.fixed?.includes(f.key) ? { ...form, readOnly: true } : form}>
        {namesWriter(f) && !readOnly && !doc.fixed?.includes(f.key) && (
          <OwnAuthor siteId={siteId} collection={collection.id} field={f} value={content.data[f.key]} refs={item.refs} pick={(choice) => {
            item.learn({ refs: [choice] });
            set(f.key, f.type === 'multiref' ? [choice.id] : choice.id);
          }} />
        )}
      </FieldControl>
    );
  };
  const address = placeOfItem(collection.route, content.slug);
  const path = address.before + (address.own && address.own + '/');
  const shownProblems = strict ? problems : [];
  const sectionOf = (event: Event) => (event.target as Element).closest?.<HTMLElement>('[data-field]')?.dataset.field?.split('[')[0] ?? '';

  return (
    <article class="item-screen">
      <header class="item-head">
        <a class="item-back" href={listUrl(collection.id)} onClick={followLink}>
          <Icon path={LEFT} /> <span>{collection.name}</span>
        </a>
        {place && place.number > 0 && place.total > 1 && (
          <nav class="item-place" aria-label={t('collections.ItemEditor.other', { name: lower(collection.name) })}>
            {place.previous
              ? <a href={itemUrl(place.previous.id)} onClick={followLink} aria-label={t('collections.ItemEditor.previous', { title: place.previous.title })} title={place.previous.title}><Icon path={LEFT} /></a>
              : <span aria-hidden="true"><Icon path={LEFT} /></span>}
            <span>{t('collections.ItemEditor.of', { number: place.number.toLocaleString(), total: place.total.toLocaleString() })}</span>
            {place.next
              ? <a href={itemUrl(place.next.id)} onClick={followLink} aria-label={t('collections.ItemEditor.next', { title: place.next.title })} title={place.next.title}><Icon path={RIGHT} /></a>
              : <span aria-hidden="true"><Icon path={RIGHT} /></span>}
          </nav>
        )}
        <span class="item-saves">
          {!item.untouched && (
            <SaveStatus
              view={{
                noun: one, status: namedStatus(queue.status, fields), offline: item.offline, editable: !readOnly, people: others, note: item.note,
                waiting: queue.waiting.length, copy: () => item.copy(), sides: item.sides(), lost: item.lost,
                elsewhere: stuck(item.id).map(({ page, name }) => ({ href: itemUrl(page), name: name || t('collections.ItemEditor.untitled') })),
              }}
              act={{
                retry: () => item.retry(), keepMine: () => queue.keepMine(), useTheirs: () => item.useTheirs(), discard: () => item.discard(),
              }}
            />
          )}
        </span>
        <span class="item-actions">
          {(can('comment') || talks.length > 0) && !item.fresh && (
            <Button variant="ghost" class="wide-only" aria-label={talks.length ? t('collections.ItemEditor.comments_open', { count: talks.length }) : t('collections.ItemEditor.comments')} title={t('collections.ItemEditor.comments')}
              aria-expanded={panel?.what === 'comments'} onClick={() => show(panel?.what === 'comments' ? undefined : { what: 'comments' })}>
              <Icon path={COMMENT} size={18} />{talks.length > 0 && <span class="count">{talks.length}</span>}
            </Button>
          )}
          {!item.fresh && (
            <Button variant="ghost" onClick={() => show({ what: 'preview' })} aria-label={t('collections.ItemEditor.preview')}><Icon path={EYE} size={18} /><span class="wide-only">{t('collections.ItemEditor.preview')}</span></Button>
          )}
          {!item.fresh && (
            <Menu variant="ghost" aria-label={t('collections.ItemEditor.more_for_this', { one })} label={<Icon path={MORE} size={18} />}>
              {others.length > 0 && <p class="menu-title narrow-only">{t('api.SaveStatus.also_here', { names: others.map(({ name }) => name).join(', ') })}</p>}
              {(can('comment') || talks.length > 0) && <button type="button" class="narrow-only" onClick={() => show({ what: 'comments' })}>{t('collections.ItemEditor.comments')}{talks.length > 0 && <small>{talks.length}</small>}</button>}
              {visible && <a href={visible} target="_blank" rel="noopener">{t('pages.entry.view')}</a>}
              {doc.live && !clean && <button type="button" onClick={() => show({ what: 'publish', start: 'changes' })}>{t('publish.others.own')}</button>}
              {doc.live && !clean && !readOnly && <button type="button" onClick={() => void backToLive()}>{t('versions.history.back')}</button>}
              {older && publisher && <button type="button" onClick={() => void putOld()}>{t('publish.said.back')}</button>}
              <button type="button" onClick={() => show({ what: 'history' })}>{t('versions.history.title')}</button>
              {can('edit') && doc.path && <button type="button" onClick={() => {
                sharePreview({ kind: 'item', id: item.id, siteId: collection.site_id, noun: one, save: () => item.flush() }).catch((cause) => announce(messageOf(cause)));
              }}>{SHARE}</button>}
              {doc.lang && <button type="button" onClick={() => void item.flush().then(() => showLanguages('item', item.id)).catch((cause) => announce(messageOf(cause)))}>{LANGUAGES}</button>}
              {adds && <button type="button" onClick={() => void duplicate()}>{t('collections.ItemEditor.duplicate')}</button>}
              {adds && <button type="button" onClick={() => go(`${collectionUrl(collection.id)}&new=${newItemId()}`)}>{t('collections.ItemEditor.new', { one })}</button>}
              {(publisher || can('delete')) && <hr />}
              {doc.live && hasLater() && <button type="button" onClick={() => {
                showLater({ kind: 'item', id: item.id, siteId: collection.site_id, title: title || t('collections.ItemEditor.untitled'), flush: () => item.flush(), changed: () => again((n) => n + 1) }).catch((cause) => announce(messageOf(cause)));
              }}>{laterTitle()}</button>}
              {publisher && doc.live && <button type="button" onClick={() => show({ what: 'unpublish' })}>{t('collections.ItemEditor.unpublish')}</button>}
              {can('delete') && <button type="button" class="danger" onClick={() => show({ what: 'trash' })}>{t('collections.ItemEditor.move_to_trash')}</button>}
            </Menu>
          )}
          <span class="publish-split">
            {/* Not disabled while it works, or the focus would have no way back from the dialog. */}
            {main && <Button variant="primary" disabled={main.off} aria-disabled={busy || undefined} onClick={main.run}>{main.label}</Button>}
            {/* Nothing waits any more: where Publish was is the way to what visitors see. */}
            {clean && !main && visible && <a class="g-button" ref={seen} href={visible} target="_blank" rel="noopener"><Icon path={AWAY} />{t('pages.entry.view')}</a>}
            {schedules && (
              <Menu variant="primary" aria-label={t('collections.ItemEditor.more_ways_to_publish')} title={t('collections.ItemEditor.more_ways_to_publish')} label={<Icon path={EXPAND} />}>
                <button type="button" onClick={() => void publish('day')}><Icon path={CALENDAR} /> {t('publish.later')}</button>
              </Menu>
            )}
            {sends && plan?.status !== 'pending' && (
              <Menu variant="primary" aria-label={t('collections.ItemEditor.more_ways_to_send')} title={t('collections.ItemEditor.more_ways_to_send')} label={<Icon path={EXPAND} />}>
                {anyway && <button type="button" disabled={busy} onClick={() => void send()}><Icon path={EYE} /> {t('pages.review.send')}</button>}
                <button type="button" onClick={() => void askNote()}><Icon path={COMMENT} /> {t('collections.ItemEditor.send_with_a_note')}</button>
              </Menu>
            )}
          </span>
        </span>
      </header>

      {item.gone && (
        <p class="item-note is-warning" role="alert">
          {t('collections.ItemEditor.this_was_moved_to_the', { one })}{' '}
          {queue.waiting.length > 0 && t('collections.ItemEditor.your_last_edits_were_not')}
          {can('delete') && <Button onClick={() => void restoreItem(item.id).then(() => item.reload()).then(() => void item.poll(), (cause) => announce(messageOf(cause)))}>{t('collections.ItemEditor.restore_it')}</Button>}
        </p>
      )}
      {plan?.status === 'pending' && (
        <p class={behind ? 'item-note is-warning' : 'item-note'} role="status"><Icon path={CALENDAR} /> <span>{t('publish.said.planned', { when: plannedText(plan.publish_at, true) })} {standing.releaseId ? t('publish.Later.it_goes_online_with_a') : approval && follows(behind ? { ...plan, current: false } : plan, approval)}</span>{' '}
          {standing.releaseId ? everywhere() && <a href={releaseUrl(standing.releaseId)}>{t('publish.Later.open_the_release')}</a> : schedules && <>
            {behind && isAhead(plan) && <Button disabled={busy} onClick={() => void keep(plan)}>{t('publish.when.use')}</Button>}{' '}
            <Button variant="ghost" onClick={() => void publish('day')}>{t('publish.when.change')}</Button>
          </>}</p>
      )}
      {plan?.status === 'stale' && !clean && (
        <p class="item-note is-warning" role="status">
          {stopped(plan, plannedText(plan.publish_at, true))}{' '}
          {publisher && ready && isAhead(plan) && <Button disabled={busy} onClick={() => void keep(plan)}>{t('publish.when.keep')}</Button>}{' '}
          {schedules && <Button variant="ghost" onClick={() => void publish('day')}>{t('publish.when.other')}</Button>}
        </p>
      )}
      {plan?.status === 'failed' && (
        <p class="item-note is-warning" role="status">{t('publish.when.stopped')} {plan.reason}{' '}
          <Button variant="ghost" onClick={look}>{t('publish.when.look')}</Button></p>
      )}
      {approval && ['in_review', 'changes_requested'].includes(approval.status) && !(Bar && deciding) && (
        <p class="item-note" role="status">
          <span>
            <strong>{STATE[approval.status]}</strong>
            {approval.status === 'in_review' ? approval.submitted_by && t('collections.ItemEditor.sent_by', { submitted_by: approval.submitted_by }) : approval.reviewed_by && t('collections.ItemEditor.by', { reviewed_by: approval.reviewed_by })}
            {approval.note && <> · “{approval.note}”</>}
          </span>{' '}
          <Button variant="ghost" onClick={deciding ? decide : look}>{deciding ? t('pages.review.look') : t('pages.review.open')}</Button>
        </p>
      )}
      {approval?.status === 'draft' && !clean && !item.gone && <p class="item-note" role="status">{lookAgain(approval)}</p>}
      {shownProblems.length > 0 && (
        <section class="item-note is-warning" aria-label={t('collections.ItemEditor.to_do_before_publishing')}>
          <strong>{shownProblems.length === 1 ? t('collections.ItemEditor.one_thing') : t('collections.ItemEditor.things', { count: shownProblems.length })} {t('collections.ItemEditor.to_do_before_this_can')}</strong>
          <ul>
            {shownProblems.map((p) => (
              <li key={p.field + p.code}>
                <Button variant="ghost" onClick={() => reveal(p.field)}>{propName(fields, p.field.split(/\[/)[0])}</Button> {p.message}
              </li>
            ))}
          </ul>
        </section>
      )}

      <div
        class="item-body"
        onFocusIn={(event) => {
          const at = sectionOf(event);
          item.focus(at);
          setField(at);
        }}
        onFocusOut={(event) => {
          if (!(event.relatedTarget as Element | null)?.closest?.('[data-field]')) item.focus('');
        }}
      >
        <div class="item-main">
          <h1 class="sr-only">{called}</h1>
          {bigTitle && (
            <TitleField
              id={bigTitle.key} label={bigTitle.name} value={title} fresh={item.untouched} readOnly={readOnly || !!doc.fixed?.includes(bigTitle.key)}
              problem={problem(bigTitle.key)} placeholder={bigTitle.options.placeholder || bigTitle.name}
              set={(value) => set(bigTitle.key, value)} writers={form.writers?.(bigTitle.key)}
            />
          )}
          {middle.map(control)}
        </div>
        <aside class="item-side" aria-label={t('collections.ItemEditor.details')}>
          <section class="item-facts">
            <span class={'state ' + tone(standing)}>{stateLine(standing)}</span>
            {besideIt(standing).map((label) => <span class="state beside" key={label}>{label}</span>)}
            {doc.fixed && <small><a class="item-fixed" href="?tab=Head%20office">{t('collections.ItemEditor.fixed_by_head_office')}</a></small>}
            <small>
              {doc.live ? t('collections.ItemEditor.published_2', { published_at: sinceText(doc.live.published_at) }) : item.fresh ? t('collections.ItemEditor.not_saved_yet') : t('collections.ItemEditor.created', { created_at: sinceText(doc.created_at) })}
              {doc.live && doc.updated_at > doc.live.published_at && t('collections.ItemEditor.edited', { updated_at: sinceText(doc.updated_at) })}
            </small>
          </section>
          {beside.map(control)}
          <PublishedOn
            value={content.seo.published_at} first={doc.first_published_at} live={!!doc.live} form={form}
            plan={plan?.status === 'pending' ? { at: plan.publish_at, change: schedules ? () => void publish('day') : undefined } : undefined}
            change={publisher && !readOnly && !doc.fixed ? (date) => set(PUBLISHED_AT, date) : undefined}
          />
          {/* Without a page of its own nobody visits it, and no search engine shows it. */}
          {(collection.route !== null || problem(SLUG)) && <AddressField
            collection={collection.id} item={item.id} route={collection.route} slug={content.slug} live={doc.live?.slug} disabled={readOnly || !!doc.fixed}
            problem={problem(SLUG)} follow={follow && isNew} before={!doc.live && !isNew}
            set={(slug) => {
              setFollow(false);
              set(SLUG, slug);
            }}
            onFollow={() => {
              setFollow(true);
              void checkAddress(collection.id, title, item.id).then(({ slug }) => slug && set(SLUG, slug), (cause) => announce(messageOf(cause)));
            }}
          />}
          {collection.route !== null && <details class="item-search-settings" open={panelOpen('search')} onToggle={(e) => keepOpen('search', e.currentTarget.open)}>
            <summary>{t('collections.ItemEditor.search_and_social')}</summary>
            <SearchPanel
              content={content} collection={collection} names={form.names} site={site} path={path} disabled={readOnly || !!doc.fixed} problem={problem}
              set={(key, value) => set(SEO + key, value)}
            />
          </details>}
        </aside>
      </div>

      {Bar && !item.gone && (
        <Bar
          subject={subject} stamp={`${doc.revision} ${!!panel}`} compare={() => show({ what: 'publish', start: 'changes' })}
          gist={async () => (await loadPanels()).gistOfItem(item)}
          otherwise={() => { setBar(undefined); look(); }} changed={() => again((n) => n + 1)}
          publish={publisher ? () => publish(undefined, true) : undefined}
          close={() => {
            setBar(undefined);
            again((n) => n + 1);
            if (/[?&]review=/.test(location.search)) stay(itemUrl(item.id));
          }}
        />
      )}
      {panel?.what === 'publish' && Panels && PublishPanel && (
        <PublishPanel
          subject={subject} mend={mend} known={panel.checks} start={panel.start} close={closePanel}
          changes={({ busy }) => (
            <Panels.ItemChanges item={item}>
              {!readOnly && doc.live && <Button disabled={busy} onClick={() => void backToLive()}>{t('versions.history.back')}</Button>}
            </Panels.ItemChanges>
          )}
        />
      )}
      {panel && panel.what !== 'publish' && Panels && (
        <Panels.ItemPanel
          what={panel.what} thread={panel.thread} item={item}
          plan={plan?.status === 'pending' ? { publishAt: plan.publish_at, by: plan.by ?? null, you: !!plan.you, current: plan.current !== false } : undefined} site={site} field={field} reveal={reveal} busy={busy} people={approval?.can_ask} send={send}
          trashed={() => {
            forget(item.id);
            go(listUrl(collection.id));
          }}
          close={closePanel}
        />
      )}
    </article>
  );
}

/** Says which field the server refused, because it may be far from what is on screen. */
function namedStatus(status: Status<ItemDoc>, fields: readonly Field[]): Status<ItemDoc> {
  if (status.kind !== 'stopped' || status.problem.reason !== 'rejected' || !status.problem.field) return status;
  const { problem } = status;
  return { ...status, problem: { ...problem, message: `${propName(fields, problem.field!.split(/[[]/)[0])}: ${problem.message}` } };
}

const folds = new Set<string>();
const panelOpen = (name: string) => folds.has(name);
/** Stays as it is while somebody goes from one item to the next. */
function keepOpen(name: string, on: boolean) {
  if (on) folds.add(name);
  else folds.delete(name);
}

function TitleField({ id, label, value, set, fresh, readOnly, problem, placeholder, writers }: {
  id: string; label: string; value: string; set: (value: string | undefined) => void;
  fresh: boolean; readOnly: boolean; problem?: string; placeholder: string; writers?: { name: string }[];
}) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (fresh) box.current?.querySelector('textarea')?.focus();
  }, []);
  return (
    <div class="item-field item-title" data-field={id} ref={box}>
      <TextArea
        id={'field-' + id} class="title-input" aria-label={label} rows={1} disabled={readOnly} value={value} placeholder={placeholder}
        aria-invalid={!!problem || undefined} aria-describedby={problem ? 'title-problem' : undefined} aria-required
        change={(next) => set(typeof next === 'string' ? next.replace(/\s*\n\s*/g, ' ') : undefined)}
        onKeyDown={(event) => {
          if (event.key !== 'Enter' || event.isComposing) return;
          event.preventDefault();
          // On to the text, like in a document.
          const next = box.current?.nextElementSibling;
          (next?.querySelector<HTMLElement>('[contenteditable=true]') ?? next?.querySelector<HTMLElement>('input, textarea, select, .rt-opening'))?.focus();
        }}
      />
      <WritingHere writers={writers} />
      {problem && <span id="title-problem" class="field-error">{problem}</span>}
    </div>
  );
}
