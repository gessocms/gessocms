import { messageOf } from '../api/message';
import { request } from '../api/request';
import { AskAi, assisted } from '../assist/offer';
import { useBuildMode, switchMode } from './mode';
import { MediaButton } from '../media/Trigger';
import { VersionsButton } from '../versions/Trigger';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { GessoHost } from '../state';
import { DEVICES } from '../state/device';
import { can } from '../state/role';
import { withApproval } from './approvals';
import { createAndSwitch, runPublish, slugError, type PublishAction } from './flow';
import { pageBackToLive, tellReplaced } from '../publish/back';
import { begin } from '../publish/begin';
import { isMoved, type Checks, type Finding } from '../publish/checks';
import { loadZone } from '../publish/siteZone';
import { besideIt, shortState, stateLine, tone, waits } from '../publish/standing';
import type { Done, Mending, Subject, With } from '../publish/subject';
import { putBack, tell, useOlder, type Went } from '../publish/went';
import { repeating, wordOf } from '../layers/repeating';
import { emptyText } from '../layers/empty';
import { findLinking, findNode } from '../state/find';
import { asLive, NEW } from '../state/standing';
import type { Node, Page } from '../state/types';
import { slugify } from '../slug';

import { TEMPLATE } from './api';
import { signOut } from './signOut';
import type { Saved } from './savedApi';
import { showPage } from '../nav';
import { hasLater, laterTitle, showLater } from '../publish/moreLater';
import { SHARE, sharePreview } from '../share/open';
import { LANGUAGES, showLanguages } from '../languages/open';
import { Button, Close, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { mayLeave, useUnsaved } from '../ui/unsaved';
import { t } from '../words';

export { openPage, showPage } from '../nav';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('pages.entry.gesso_not_booted'));
  return h;
}


/** Top-bar New and Publish. Loaded from assets/pages.js so the initial bundle stays small. */
/** What people read for the parts of the editor, and for the layouts of a new page. */
const PANELS: Record<string, string> = { Layers: t('pages.entry.layers'), Canvas: t('pages.entry.canvas'), Inspector: t('pages.entry.inspector'), 'Page content': t('pages.entry.page_content') };
const MODES = {
  edit: { name: t('pages.design.modes.edit.name'), hint: t('pages.design.modes.edit.hint') },
  build: { name: t('pages.design.modes.build.name'), hint: t('pages.design.modes.build.hint') },
  ai: { name: t('pages.design.modes.ai.name'), hint: t('pages.design.modes.ai.hint') },
};
const LAYOUTS: Record<string, string> = {
  blank: t('pages.layouts.blank'), article: t('pages.layouts.article'), landing: t('pages.Workspace.landing_page'),
  about: t('pages.layouts.about'), contact: t('pages.layouts.contact'), prices: t('pages.layouts.prices'), gallery: t('pages.layouts.gallery'), team: t('pages.layouts.team'),
};
/** What each of them begins with, as a small drawing. */
const DRAWN: Record<string, string[]> = {
  blank: [], article: ['title', 'line', 'second', 'third', 'short'], landing: ['title', 'short', 'button', 'picture'],
  about: ['title', 'line', 'short', 'picture'], contact: ['title', 'field', 'field-b', 'button'], prices: ['title', 'line', 'second', 'third', 'fourth'],
  gallery: ['title', 'box', 'box-b', 'box-c', 'box-d'], team: ['title', 'box', 'box-b', 'line', 'second'],
};
/** Most sites call a page of these kinds so. */
const isNamed = (layout: string) => !['blank', 'article', 'landing'].includes(layout);

export function PageActions({ dashboard = false }: { dashboard?: boolean } = {}) {
  const h = host();
  const page = h.useDoc((s) => s.page);
  const writer = can('edit');
  const publisher = can('publish');
  const approver = can('approve');
  const standing = page?.standing ?? NEW;
  // It has no address: no page of its own to find, link to or make the front.
  const placeless = page?.kind === 'item_template' || page?.kind === 'part';
  const open = waits(standing);
  const [live, setLive] = useState<typeof import('./Live')>();
  useEffect(() => {
    if (!writer) return;
    const url = './live.js';
    void (import.meta.env.DEV ? import('./Live') : import(/* @vite-ignore */ url)).then(setLive, () => {});
  }, [writer]);
  /** Where visitors see it. The button in the bar and the one in the menu both lead there. */
  const [address, setAddress] = useState<string | null>();
  const visible = !dashboard && !placeless && standing.public ? page?.id : undefined;
  useEffect(() => {
    let gone = false;
    setAddress(undefined);
    if (visible) void live?.livePage(visible).then((page) => gone || setAddress(page.url ?? page.path), () => {});
    return () => void (gone = true);
  }, [visible, live, standing.pending]);
  const [panel, show] = useState<{ id: string; View: typeof import('../publish/PagePanel').PagePanel; known?: Checks; start?: 'day' | 'changes' }>();
  const [google, setGoogle] = useState<{ id: string; View: typeof import('./Google').Google }>();
  const [comments, setComments] = useState<{ id: string; thread?: string; View: typeof import('./Comments').Comments }>();
  function toggleComments() {
    if (comments?.id !== page?.id) void openComments();
    else if (mayLeave()) setComments(undefined);
  }
  async function openComments(thread?: string) {
    if (!page) return;
    try {
      const url = './comments.js';
      const { Comments } = import.meta.env.DEV ? await import('./Comments') : await import(/* @vite-ignore */ url);
      if (h.store.getState().page?.id !== page.id) return;
      setComments({ id: page.id, thread, View: Comments });
      if (thread) {
        const link = new URL(location.href);
        link.searchParams.delete('comment');
        history.replaceState(history.state, '', link);
      }
    } catch {
      setNote(t('pages.entry.unable_to_open_comments_try'));
    }
  }
  useEffect(() => {
    if (dashboard || !page) return;
    const url = new URLSearchParams(location.search);
    const thread = url.get('comment');
    if (thread && url.get('page') === page.id) void openComments(thread);
  }, [page?.id, dashboard]);
  async function look(start?: 'day' | 'changes', known?: Checks) {
    if (!page) return;
    try {
      const url = './publish.js';
      const m: typeof import('../publish/PagePanel') =
        import.meta.env.DEV ? await import('../publish/PagePanel') : await import(/* @vite-ignore */ url);
      if (h.store.getState().page?.id === page.id) show({ id: page.id, View: m.PagePanel, known, start });
    } catch {
      setNote(t('publish.panel.failed'));
    }
  }
  const [review, setReview] = useState<{ id: string; View: typeof import('../publish/ReviewBar').ReviewBar }>();
  /** Decide about the draft of a colleague, beside its text. */
  async function decide() {
    if (!page) return;
    // Only whoever may approve has something to decide.
    if (!approver) return void look();
    try {
      const url = './reviewBar.js';
      const m: typeof import('../publish/ReviewBar') = import.meta.env.DEV ? await import('../publish/ReviewBar') : await import(/* @vite-ignore */ url);
      if (h.store.getState().page?.id === page.id) setReview({ id: page.id, View: m.ReviewBar });
    } catch {
      setNote(t('publish.panel.failed'));
    }
  }
  async function openGoogle() {
    if (!page) return;
    try {
      const url = './metadata.js';
      const m: typeof import('./Google') = import.meta.env.DEV ? await import('./Google') : await import(/* @vite-ignore */ url);
      if (h.store.getState().page?.id === page.id) setGoogle({ id: page.id, View: m.Google });
    } catch {
      setNote(t('publish.panel.failed'));
    }
  }
  useEffect(() => {
    if (dashboard || !page || !(writer || approver)) return;
    const url = new URL(location.href);
    if (url.searchParams.get('review') !== '1' || url.searchParams.get('page') !== page.id) return;
    url.searchParams.delete('review');
    history.replaceState(history.state, '', url);
    void (standing.review === 'approved' ? look() : decide());
  }, [page?.id, dashboard, writer]);
  // The search, and the list of what is left to do, lead to the block that has
  // the words, or to what search engines read.
  useEffect(() => {
    const url = new URL(location.href);
    const block = url.searchParams.get('block'), google = url.searchParams.has('google');
    if (dashboard || !page || !(block || google) || url.searchParams.get('page') !== page.id) return;
    url.searchParams.delete('block');
    url.searchParams.delete('google');
    history.replaceState(history.state, '', url);
    if (google) void openGoogle();
    else if (findNode(page.root, block!)) h.store.select(block!);
  }, [page?.id, dashboard]);
  // A day that is planned is told on the clock of the site.
  const [, zoned] = useState(false);
  useEffect(() => {
    if (standing.goesLiveAt) void loadZone().then(() => zoned(true));
  }, [standing.goesLiveAt]);
  const [Account, setAccount] = useState<typeof import('../auth/Account').Account | null>(null);
  const [failed, setFailed] = useState(false);
  const openAccount = async () => {
    const url = './account.js';
    try {
      const mod = import.meta.env.DEV ? await import('../auth/Account') : await import(/* @vite-ignore */ url);
      setAccount(() => mod.Account);
      setFailed(false);
    } catch {
      setFailed(true);
    }
  };
  const build = useBuildMode();
  const [focus, setFocus] = useState(false);
  const [section, setSection] = useState('Canvas');
  // Whatever puts the cursor on the page also shows the page.
  useEffect(() => {
    const canvas = () => setSection('Canvas');
    addEventListener('gesso:canvas', canvas);
    return () => removeEventListener('gesso:canvas', canvas);
  }, []);
  const [tools, setTools] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const toMenu = () => menu.current?.querySelector('button')?.focus();
  const device = h.useDoc((s) => s.device);
  useEffect(() => {
    if (!tools) return;
    const dismiss = (e: Event) => {
      if (!menu.current?.contains(e.target as Element)) setTools(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setTools(false);
        toMenu();
      }
    };
    document.addEventListener('pointerdown', dismiss);
    document.addEventListener('focusin', dismiss);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('pointerdown', dismiss);
      document.removeEventListener('focusin', dismiss);
      document.removeEventListener('keydown', escape);
    };
  }, [tools]);
  const [signingOut, setSigningOut] = useState(false);
  const leave = async () => {
    setSigningOut(true);
    try {
      await signOut();
    } catch {
      setNote(t('pages.entry.couldnt_sign_out_check_your'));
    } finally {
      setSigningOut(false);
    }
  };
  const older = useOlder(page?.id);
  const putOld = async (went: Went) => {
    setNote('back');
    try {
      await putBack(went);
      setNote('');
    } catch (e) {
      setNote(messageOf(e));
    }
  };
  /** While somebody writes, a phone shows what goes with it in place of the panels. */
  const [writing, setWriting] = useState(false);
  useEffect(() => {
    const written = (event: Event) => setWriting(!!(event as CustomEvent).detail);
    addEventListener('gesso:writing', written);
    return () => removeEventListener('gesso:writing', written);
  }, []);
  const selection = h.useDoc((s) => s.selection);
  const box = writing && page && selection ? repeating(page.root, selection) : undefined;
  // The button that published is gone, and with it the place of the keyboard.
  const spent = useRef(false);
  useEffect(() => void (spent.current = false), [page?.id]);
  useEffect(() => {
    if (open || panel) spent.current = true;
    else if (spent.current) {
      spent.current = false;
      if (document.activeElement === document.body) [...menu.current!.parentElement!.querySelectorAll<HTMLElement>('.view-page, .menu-toggle')].find((el) => el.offsetParent)?.focus();
    }
  }, [open, !!panel, page?.id]);
  const [note, setNote] = useState('');
  const [creating, setCreating] = useState(false);
  useEffect(() => {
    if (!focus || tools || creating || Account) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !document.querySelector('dialog[open], [role=dialog]')) setFocus(false);
    };
    const canvasEscape = (event: MessageEvent) => {
      const canvas = document.querySelector<HTMLIFrameElement>('.canvas-frame');
      if (canvas && event.source === canvas.contentWindow && event.data?.type === 'gesso:exit-focus') setFocus(false);
    };
    addEventListener('keydown', escape);
    addEventListener('message', canvasEscape);
    return () => {
      removeEventListener('keydown', escape);
      removeEventListener('message', canvasEscape);
    };
  }, [focus, tools, creating, Account]);
  const busy = note === 'publish' || note === 'unpublish' || note === 'back';
  const err = busy ? '' : note;
  /** Publish at once, or say what there is to decide. */
  const go = async (approved = false) => {
    if (!page || busy) return;
    if (!publisher) return void (approver && !writer ? decide() : look());
    setNote('publish');
    tell(undefined);
    try {
      if (h.undecided && !(await h.undecided())) return setNote('');
      const checks = await begin(pageSubject(page), (known) => void look(undefined, known), approved);
      setNote('');
      if (checks !== null) await look(undefined, checks);
    } catch (e) {
      setNote(messageOf(e));
    }
  };
  const unpublish = async (plan?: string) => {
    if (!page || busy) return;
    setNote('unpublish');
    tell(undefined);
    const change = page.siteId ? { siteId: page.siteId, kind: 'page.unpublish' as const, targetId: page.id } : null;
    try {
      const done = await withApproval('publish', change, (extra) => publishCurrent('unpublish', { plan }, extra));
      setNote('');
      if (done) tell({ what: 'offline', subject: pageSubject(page), done: done.value });
    } catch (e) {
      setNote(messageOf(e));
    }
  };
  const backToLive = async () => {
    if (!page || busy) return;
    setNote('back');
    tell(undefined);
    try {
      await pageSubject(page).backToLive!();
      setNote('');
    } catch (e) {
      setNote(messageOf(e));
    }
  };
  async function readdress(home: boolean) {
    if (!page) return;
    setNote('');
    try {
      await h.flushPersist();
      const url = './pageAddress.js';
      const m: typeof import('./PageAddress') =
        import.meta.env.DEV ? await import('./PageAddress') : await import(/* @vite-ignore */ url);
      const ref = { id: page.id, name: page.name, slug: page.slug ?? null, siteId: page.siteId };
      if (!await (home ? m.makeHomePage(ref) : m.renamePage(ref))) return;
      await h.pullPage?.();
    } catch (e) {
      setNote(messageOf(e));
    }
  }
  // The second part has no room on a phone.
  const verb = !publisher && writer ? t('publish.bar.send') : !publisher && approver ? t('publish.bar.look') : t('publish.button');
  const publishing = busy && note === 'publish';
  const unpublishing = busy && note === 'unpublish';
  const designer = can('design');
  // Suggestions need a key. Without one there is nothing to offer beside the page: it is entered in the settings.
  const suggests = writer && !designer && assisted();
  const other = build ? 'edit' : designer ? 'build' : suggests ? 'ai' : undefined;
  return (
    <>
      {!dashboard && <>
        {(designer || suggests || build) && <div class="editor-mode" role="group" aria-label={t('pages.entry.editing_mode')}>
          {(['edit', designer ? 'build' : 'ai'] as const).map(mode => (
            <button key={mode} aria-pressed={build === (mode !== 'edit')} title={MODES[mode].hint}
              onClick={() => { setSection('Canvas'); setFocus(false); switchMode(mode); }}>{MODES[mode].name}</button>
          ))}
        </div>}
        <nav class="editor-switch" aria-label={t('pages.entry.editor_panels')}>
          {!build && writing && <>
            {box && <button type="button" class="switch-more" onClick={() => h.act?.({ what: 'again', id: box.children.at(-1)!.id })}>{t('canvas.hands.add_another', { word: wordOf(box) })}</button>}
            <button type="button" class="switch-done" onClick={() => dispatchEvent(new Event('gesso:done'))}>{t('pages.entry.done')}</button>
          </>}
          {(build ? ['Layers', 'Canvas', 'Inspector'] : ['Canvas', 'Page content']).map(name => (
            <button type="button" key={name} data-panel={name} aria-pressed={section === name}
              onClick={() => { setSection(name); setTools(false); }}>{name === 'Layers' && !designer ? PANELS['Page content'] : name === 'Inspector' && !designer ? t('pages.design.modes.ai.name') : PANELS[name]}</button>
          ))}
        </nav>
        {page && <span class="edit-status">
          <span class={'state ' + tone(standing)}>{shortState(standing) === stateLine(standing) ? stateLine(standing) : <><span class="wide-state">{stateLine(standing)}</span><span class="short-state">{shortState(standing)}</span></>}</span>
          {besideIt(standing).map(label => <span class="state beside" key={label}>{label}</span>)}
        </span>}
        {/* Whoever hid the panels finds the way back where it cannot be missed. */}
        {focus && <button type="button" class="focus-toggle" title={t('pages.entry.show_panels_esc')} onClick={() => setFocus(false)}>{t('pages.entry.show_panels')}</button>}
      </>}
      {comments && page?.id === comments.id && <comments.View key={page.id} pageId={page.id}
        initialThread={comments.thread} onClose={() => { setComments(undefined); toMenu(); }}
        onReveal={() => setSection('Canvas')} />}
      {panel && page && page.id === panel.id && (
        <panel.View
          key={page.id} subject={pageSubject(page)} known={panel.known} start={panel.start}
          mend={mending(page.siteId, page.root, () => setSection('Canvas'), placeless ? undefined : () => void openGoogle())}
          backToLive={async () => { await backToLive(); show(undefined); }}
          close={() => show(undefined)}
        />
      )}
      {review && page?.id === review.id && (
        <review.View
          key={'review' + page.id} subject={pageSubject(page)} stamp={`${standing.review} ${standing.pending} ${!!panel}`}
          otherwise={() => { setReview(undefined); void look(); }} compare={() => void look('changes')}
          publish={publisher ? () => go(true) : undefined}
          close={() => {
            setReview(undefined);
            requestAnimationFrame(() => document.activeElement === document.body && toMenu());
          }}
        />
      )}
      {google && page?.id === google.id && (
        <google.View id={page.id} writer={writer} saved={() => void h.pullPage?.()} close={() => setGoogle(undefined)} />
      )}
      {!dashboard && page && !placeless && <ViewPage id={page.id} address={address} class="view-page" />}
      {page && open && (publisher || writer || approver) && (
        <button
          type="button"
          class="publish"
          aria-keyshortcuts={t('canvas.hands.controlenter_metaenter')}
          aria-busy={publishing}
          aria-disabled={busy || undefined}
          data-err={err ? '1' : undefined}
          title={err || undefined}
          onClick={() => void go()}
        >
          {publishing ? t('publish.publishing') : verb}
        </button>
      )}
      {err && (
        <p class="publish-err" role="alert">
          {err}
        </p>
      )}
      <div class="action-menu" ref={menu}>
        <button class="menu-toggle" aria-label={t('pages.entry.menu')} title={t('pages.entry.menu')} aria-expanded={tools}
          aria-controls="workspace-actions" onClick={() => setTools(!tools)}>
          <svg width="20" height="20" viewBox="0 0 20 20" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
            <path d={tools ? 'M4 4l12 12M4 16L16 4' : 'M2 5h16M2 10h16M2 15h16'} />
          </svg>
        </button>
        <div id="workspace-actions" class="action-list" onClickCapture={e => {
          if (!(e.target as Element).closest('.action-list > button')) return;
          setTools(false);
          // What was chosen is hidden now. A dialog that it opens returns focus here,
          // so this comes before the button's own handler, which may open it at once.
          toMenu();
        }}>
          {!dashboard && <>
            <div class="devices" role="group" aria-label={t('pages.entry.canvas_width')}>
              {DEVICES.map(d => <button key={d.id} type="button" class="icon-btn" aria-label={`${d.label} (${d.w}px)`}
                title={`${d.label} ${d.w}px`} aria-pressed={device === d.id} onClick={() => h.store.setDevice(d.id)}>
                <svg viewBox="0 0 16 16" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true"><path d={d.d} /></svg>
              </button>)}
            </div>
            {!focus && <button type="button" class="focus-menu" onClick={() => { setSection('Canvas'); setFocus(true); }}>{t('pages.entry.hide_panels')}</button>}
            {page && other && <button type="button" class="mode-menu" onClick={() => { setSection('Canvas'); switchMode(other); }}>{MODES[other].name}</button>}
            <hr />
            {page && !placeless && <ViewPage id={page.id} address={address} class="view-menu" />}
            {page && <button type="button" onClick={() => toggleComments()}>{t('pages.entry.comments')}</button>}
            {page && !placeless && <button type="button" onClick={() => void openGoogle()}>{t('publish.google')}</button>}
            {page && writer && !placeless && <button type="button" onClick={() => {
              sharePreview({ kind: 'page', id: page.id, siteId: page.siteId ?? '', noun: t('api.persist.page'), save: () => h.flushPersist() }).catch(e => setNote(messageOf(e)));
            }}>{SHARE}</button>}
            {page?.lang && <button type="button" onClick={() => void h.flushPersist().then(() => showLanguages('page', page.id)).catch(e => setNote(messageOf(e)))}>{LANGUAGES}</button>}
            <VersionsButton onRestored={(undoable, some) => page && tellReplaced(h, pageSubject(page), {
              title: some ? t('versions.history.picks.done') : t('versions.history.restoredTitle'), line: asLive(h.store.getState().page?.standing) ? t('versions.history.restoredLive') : t('versions.history.restoredLine'),
            }, undoable)} />
            <hr />
            {page && open && publisher && <button type="button" onClick={() => void look('day')}>{t('publish.later')}</button>}
            {page && standing.public && !page.collectionId && page.kind !== 'part' && hasLater() && <button type="button" onClick={() => {
              const { flush, refresh } = pageSubject(page);
              showLater({ kind: 'page', id: page.id, siteId: page.siteId, title: page.name, flush, changed: () => void refresh() }).catch(e => setNote(messageOf(e)));
            }}>{laterTitle()}</button>}
            {page && standing.public && open && <button type="button" onClick={() => void look('changes')}>{t('publish.others.own')}</button>}
            {page && standing.public && open && writer && <button type="button" disabled={busy} onClick={() => void backToLive()}>{t('publish.bar.back')}</button>}
            {older && publisher && <button type="button" disabled={busy} onClick={() => void putOld(older)}>{t('publish.said.back')}</button>}
            {page && writer && <button type="button" onClick={() => void readdress(false)}>{placeless ? t('pages.entry.rename') : t('pages.entry.rename_or_change_address')}</button>}
            {page?.slug && writer && <button type="button" onClick={() => void readdress(true)}>{t('pages.entry.make_home_page')}</button>}
          </>}
          {standing.public && (
            <button
              type="button"
              class="text-btn"
              disabled={!live || busy}
              aria-busy={unpublishing}
              onClick={() => live!.leave(page!.id, 'unpublish', page!.siteId).then(go => go && void unpublish(go.plan), e => setNote(messageOf(e)))}
            >
              {unpublishing ? t('pages.entry.unpublishing') : t('pages.entry.unpublish')}
            </button>
          )}
          {!dashboard && <>
            <hr />
            {writer && <button type="button" class="new-page" onClick={() => setCreating(true)}>{t('pages.entry.new_page')}</button>}
            <MediaButton />
            <hr />
          </>}
          <button type="button" class="account-trigger" onClick={openAccount} aria-haspopup="dialog">
            {failed ? t('pages.entry.retry_account') : t('pages.entry.account')}
          </button>
          <button type="button" class="text-btn sign-out" disabled={signingOut || busy} onClick={leave}>
            {t('pages.entry.sign_out')}
          </button>
        </div>
      </div>
      {live && <live.Live />}
      {Account && <Account close={() => setAccount(null)} />}
      {creating && <NewPageDialog dashboard={dashboard} onClose={() => setCreating(false)} />}
    </>
  );
}

/** The page in a new window: as visitors see it, or how it will look before anybody can. */
function ViewPage({ id, address, class: look }: { id: string; address?: string | null; class: string }) {
  const show = async () => {
    // What was typed a moment ago is on it.
    if (!address) await host().flushPersist().catch(() => {});
    open(address || `/api/editor/pages/${encodeURIComponent(id)}/preview`, '_blank', 'noopener');
  };
  return (
    <button type="button" class={look} title={address ? t('pages.entry.view_live') : t('pages.entry.view_draft')} onClick={() => void show()}>
      <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 11l6-6M6 5h5v5" /></svg>
      {t('pages.entry.view')}
    </button>
  );
}

/** Publish or unpublish the open page. Flushes saves first and records the result on the store. */
export function publishCurrent(action: PublishAction, what: With & { plan?: string }, headers?: Record<string, string>): Promise<Done> {
  const h = host();
  const page = h.store.getState().page;
  return runPublish({
    allowed: can('publish'),
    headers,
    what,
    plan: what.plan,
    action,
    page: page ? { id: page.id } : null,
    flush: () => h.flushPersist(),
    sticky: () => h.saveError(),
    cookie: document.cookie,
    post: fetch,
    setStanding: (id, standing) => h.store.setStanding(id, standing),
  });
}

/** The open page, for everything that publishes. */
function pageSubject({ id, name, kind, siteId }: Page): Subject {
  const h = host();
  const template = kind === 'item_template';
  const part = kind === 'part';
  return {
    kind: 'page', id, name, siteId, part, layout: template,
    one: part ? t('publish.things.part') : template ? t('publish.things.design') : t('publish.things.page'),
    async flush() {
      await h.flushPersist();
      const stuck = h.saveError();
      if (stuck) throw new Error(stuck);
    },
    async refresh() {
      if (h.store.getState().page?.id === id) await h.pullPage?.();
    },
    publish: (what, headers) => publishCurrent('publish', what, headers).catch((cause: unknown) => {
      if (isMoved(cause)) void h.pullPage?.();
      throw cause;
    }),
    backToLive() { return pageBackToLive(h, this); },
  };
}

/** Finds the place of a finding on the open page. */
function mending(siteId: string | undefined, root: Node, reveal: () => void, google?: () => void): Mending {
  const h = host();
  const place = ({ nodes, links }: Finding) => nodes?.map((id) => findNode(root, id)).find((node) => !!node) ?? (links && findLinking(root, links));
  return {
    site: siteId,
    has: (finding) => !!place(finding),
    reveal(finding) {
      reveal();
      h.store.select(place(finding)!.id);
    },
    picture(finding) {
      const node = finding.code === 'alt' ? place(finding) : undefined;
      if (node?.kind !== 'image' || node.binding || !node.props.src) return;
      return {
        src: node.props.src,
        save(alt) {
          h.store.apply([{ op: 'set', id: node.id, prop: 'alt', value: alt }]);
          return h.flushPersist();
        },
      };
    },
    google,
  };
}

export function NewPageDialog({ onClose, dashboard, siteId, initialLayout = 'blank' }: { initialLayout?: string; onClose: () => void; dashboard?: boolean; siteId?: string }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [layout, setLayout] = useState(initialLayout);
  const [saved, setSaved] = useState<Saved[]>([]);
  const site = siteId ?? host().store.getState().page?.siteId;
  // Without them a page can still start from one of the others.
  useEffect(() => { if (site) void request<{ templates: Saved[] }>(`/sites/${encodeURIComponent(site)}/page-templates`).then(({ templates }) => setSaved(templates), () => {}); }, [site]);
  const [title, setTitle] = useState('');
  const [slug, setSlug] = useState('');
  const [edited, setEdited] = useState(false);
  const errors = useFieldErrors();
  const [busy, setBusy] = useState(false);
  const { mayClose, done } = useUnsaved((!!title.trim() && title !== LAYOUTS[layout]) || edited);
  const shown = edited ? slug : slugify(title);
  const spelled = !edited && !shown && !!title.trim();
  const slugProblem = edited ? slugError(shown.trim()) : null;

  useLayoutEffect(() => {
    const open = dialog.current!;
    open.showModal();
    open.querySelector('input')?.focus();
    // Closed, and not only removed, it gives the focus back.
    return () => open.close();
  }, []);

  const choose = (value: string) => {
    // Until somebody writes a title of their own.
    if (!title.trim() || title === LAYOUTS[layout]) setTitle(isNamed(value) ? LAYOUTS[value] : '');
    setLayout(value);
  };
  const dismiss = () => {
    if (!busy && mayClose()) onClose();
  };
  const submit = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    const h = host();
    setBusy(true);
    errors.clear();
    try {
      const page = h.store.getState().page;
      await createAndSwitch(
        { title, slug: spelled ? undefined : shown, siteId: page?.siteId, layout },
        {
          hasPage: !!page,
          flush: () => h.flushPersist(),
          sticky: () => h.saveError(),
          cookie: document.cookie,
          post: fetch,
          nodeOk: h.isNode,
          load: async (next) => {
            done();
            // It opens with the cursor where somebody writes next.
            const words = emptyText(next.root);
            if (dashboard) return location.assign('?page=' + encodeURIComponent(next.id) + (words ? '&write=1' : ''));
            await showPage(next, 'push');
            // The dialog gives the focus back when it closes, which is before this.
            if (words) setTimeout(() => h.write?.(words));
          },
        },
      );
      onClose();
    } catch (err) {
      errors.fail(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <dialog ref={dialog} class="media-picker page-dialog" aria-label={t('pages.entry.new_page')}
      onCancel={e => { e.preventDefault(); dismiss(); }}
      onClose={() => {
        if (!dialog.current) return;
        // Escape pressed twice closes it without asking.
        dialog.current.showModal();
        dismiss();
      }}>
        <header>
          <h2>{t('pages.entry.new_page')}</h2>
          <Close label={t('pages.entry.close_new_page')} disabled={busy} onClick={dismiss} />
        </header>
        <form class="page-form" onSubmit={submit}>
          <label>
            {t('pages.entry.title')}
            <Input
              aria-label={t('pages.entry.page_title')}
              value={title}
              onInput={(e) => { errors.clear(); setTitle(e.currentTarget.value); }}
              {...errors.at('title')}
            />
          </label>
          {errors.note('title')}
          <label>
            {t('pages.entry.page_path')}
            <Input
              aria-label={t('pages.entry.page_slug')}
              value={shown}
              onInput={(e) => {
                errors.clear();
                setEdited(true);
                setSlug(e.currentTarget.value);
              }}
              {...errors.at('slug', errors.note('slug') ? undefined : 'new-page-path')}
            />
          </label>
          {errors.note('slug') ?? <small id="new-page-path" class={slugProblem ? 'field-error' : 'content-muted'}>
            {slugProblem ?? (shown ? '/' + shown : title.trim() || edited ? t('pages.entry.homepage') : t('pages.entry.follows_the_title'))}
          </small>}
          <AskAi want={() => ({ what: 'page' })}>{t('pages.entry.draft_with_ai')}</AskAi>
          <fieldset class="layout-options" disabled={busy}>
            <legend>{t('pages.entry.starting_layout')}</legend>
            {Object.keys(LAYOUTS).map(value => <label key={value} class={value}>
              <input type="radio" name="layout" checked={layout === value} onChange={() => choose(value)} />
              <span class="layout-drawing" aria-hidden="true">{DRAWN[value].map(part => <i key={part} class={part} />)}</span>
              <span>{LAYOUTS[value]}</span>
            </label>)}
            {saved.length > 0 && <div class="layout-saved" role="group" aria-label={t('pages.SavedTemplates.templates')}>
              {saved.map(({ id, name }) => <label key={id}>
                <input type="radio" name="layout" checked={layout === TEMPLATE + id} onChange={() => setLayout(TEMPLATE + id)} />
                <span class="layout-drawing" aria-hidden="true">{DRAWN.article.map(part => <i key={part} class={part} />)}</span>
                <span>{name}</span>
              </label>)}
            </div>}
          </fieldset>
          {errors.rest()}
          <div class="confirm-actions">
            <Button type="submit" variant="primary" disabled={busy}>{busy ? t('pages.entry.creating') : t('pages.entry.create')}</Button>
          </div>
        </form>
    </dialog>
  );
}
