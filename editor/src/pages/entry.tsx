import { useBuildMode, switchMode } from './mode';
import { MediaButton } from '../media/Trigger';
import { VersionsButton } from '../versions/Trigger';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { csrfFromCookie } from '../api/csrf';
import type { GessoHost } from '../state';
import { DEVICES } from '../state/device';
import { can } from '../state/role';
import type { Outcome } from './api';
import { withApproval, type Send } from './approvals';
import { createAndSwitch, runPublish, showPublishButton, slugError, type PublishAction } from './flow';
import { slugify } from '../slug';

import { showPage } from '../nav';
import { useFieldErrors } from '../ui/fieldErrors';
import { forgetUnsaved, mayLeave, useUnsaved } from '../ui/unsaved';
import { t } from '../words';

export { openPage, showPage } from '../nav';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('pages.entry.gesso_not_booted'));
  return h;
}

const message = (e: unknown) => (e instanceof Error ? e.message : t('pages.entry.something_went_wrong'));

/** Top-bar New and Publish. Loaded from assets/pages.js so the initial bundle stays small. */
/** What people read for the parts of the editor, and for the layouts of a new page. */
const PANELS: Record<string, string> = { Layers: t('pages.entry.layers'), Canvas: t('pages.entry.canvas'), Inspector: t('pages.entry.inspector'), 'Page content': t('pages.entry.page_content') };
const LAYOUTS: Record<string, string> = { blank: 'blank', article: 'article', landing: 'landing' };

export function PageActions({ dashboard = false }: { dashboard?: boolean } = {}) {
  const h = host();
  const page = h.useDoc((s) => s.page);
  const writer = can('edit');
  const publisher = can('publish');
  const approver = can('approve');
  const published = page?.publishedAt != null;
  // It has no address: no page of its own to find, link to or make the front.
  const template = page?.kind === 'item_template';
  const [changed, mark] = useState('');
  const canPublish = showPublishButton(page) || page?.id === changed;
  const [live, setLive] = useState<typeof import('./Live')>();
  const [result, setResult] = useState<import('./Live').Result>();
  useEffect(() => {
    if (!writer) return;
    const url = './live.js';
    void (import.meta.env.DEV ? import('./Live') : import(/* @vite-ignore */ url)).then(setLive, () => {});
  }, [writer]);
  const [panel, show] = useState<{ id: string; review: boolean; View: typeof import('./Review').Review }>();
  const [comments, setComments] = useState<{ id: string; thread?: string; View: typeof import('./Comments').Comments }>();
  const commentsButton = useRef<HTMLButtonElement>(null);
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
  async function inspect(review: boolean) {
    if (!page) return;
    try {
      const url = './review.js';
      const m = import.meta.env.DEV ? await import('./Review') : await import(/* @vite-ignore */ url);
      if (h.store.getState().page?.id === page.id) show({ id: page.id, review, View: m.Review });
    } catch {
      setNote(t('pages.entry.unable_to_open_the_page'));
    }
  }
  useEffect(() => {
    if (dashboard || !page || !(writer || approver)) return;
    const url = new URL(location.href);
    if (url.searchParams.get('review') !== '1' || url.searchParams.get('page') !== page.id) return;
    url.searchParams.delete('review');
    history.replaceState(history.state, '', url);
    void inspect(true);
  }, [page?.id, dashboard, writer]);
  const [Account, setAccount] = useState<typeof import('../auth/Account').Account | null>(null);
  const [failed, setFailed] = useState(false);
  const openAccount = async () => {
    const url = './account.js?v=2';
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
  const [section, setSection] = useState(t('pages.entry.canvas'));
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
  const signOut = async () => {
    if (!mayLeave()) return;
    setSigningOut(true);
    try {
      try {
        await h.flushPersist();
      } catch {
        if (!confirm(t('pages.entry.some_edits_arent_saved_yet'))) return;
        h.leaving = true;
      }
      const response = await fetch('/api/auth/logout', {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
        body: '{}',
      });
      if (!response.ok && response.status !== 401) throw new Error();
      forgetUnsaved();
      location.replace(location.pathname);
    } catch {
      setNote(t('pages.entry.couldnt_sign_out_check_your'));
    } finally {
      setSigningOut(false);
    }
  };
  const [note, setNote] = useState('');
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!focus || tools || open || Account) return;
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
  }, [focus, tools, open, Account]);
  const busy = note === 'publish' || note === 'unpublish';
  const err = busy ? '' : note;
  const publish = (action: PublishAction, headers?: Record<string, string>, also?: string[]) => {
    if (!page || busy) return;
    setNote(action);
    setResult(undefined);
    const send: Send<Outcome> = (extra) => publishCurrent(action, extra, also);
    const change = page.siteId ? { siteId: page.siteId, kind: 'page.unpublish' as const, targetId: page.id } : null;
    const run = action === 'publish'
      ? send(headers).then(value => ({ value }))
      : withApproval('publish', change, send);
    run.then(
      (done) => {
        if (!done) return setNote('');
        mark('');
        setNote(live || !done.value.error ? '' : done.value.error);
        setResult({ ...done.value, name: page.name, id: page.id, template: template ? action : undefined });
      },
      (e: unknown) => setNote(message(e)),
    );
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
      // A new title or address waits for the next publish; a new home page is live.
      if (!home) mark(page.id);
      await h.pullPage?.();
    } catch (e) {
      setNote(message(e));
    }
  }
  // The second part has no room on a phone.
  const [verb, rest] = !publisher && writer ? [t('pages.entry.check'), t('pages.entry.and_send')] : !publisher && approver ? [t('pages.entry.review'), '']
    : [t('pages.entry.publish'), published ? ' changes' : ''];
  const publishing = busy && note === 'publish';
  const unpublishing = busy && note === 'unpublish';
  return (
    <>
      {!dashboard && <>
        <button class="focus-toggle" aria-pressed={focus} title={focus ? t('pages.entry.show_panels_esc') : t('pages.entry.hide_panels')}
          onClick={() => setFocus(!focus)}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
            <path d={focus ? 'M1 5h4V1M11 1v4h4M15 11h-4v4M5 15v-4H1' : 'M1 5V1h4M11 1h4v4M15 11v4h-4M5 15H1v-4'} />
          </svg>
          {focus ? t('pages.entry.exit_focus') : t('pages.entry.focus')}
        </button>
        <div class="editor-mode" role="group" aria-label={t('pages.entry.editing_mode')}>
          {[false, true].map(on => (
            <button key={String(on)} aria-pressed={build === on}
              title={on ? t('pages.entry.design_layouts_manage_collections_and') : t('pages.entry.edit_text_links_and_images')}
              onClick={() => { setSection(t('pages.entry.canvas')); setFocus(false); switchMode(on); }}>{on ? t('pages.entry.build') : t('pages.entry.edit')}</button>
          ))}
        </div>
        <nav class="editor-switch" aria-label={t('pages.entry.editor_panels')}>
          {(build ? [t('pages.entry.layers'), t('pages.entry.canvas'), t('pages.entry.inspector')] : [t('pages.entry.canvas'), t('pages.entry.page_content')]).map(name => (
            <button type="button" key={name} data-panel={name} aria-pressed={section === name}
              onClick={() => { setSection(name); setTools(false); }}>{PANELS[name]}</button>
          ))}
        </nav>
        {page && <span class="edit-status" data-live={published && !canPublish ? "yes" : "no"}>{published ? canPublish ? t('pages.entry.unpublished_changes') : t('pages.entry.published') : t('pages.entry.draft')}</span>}
      </>}
      {dashboard && <button type="button" class="text-btn" aria-label={t('pages.entry.new_page')} disabled={!writer} onClick={() => setOpen(true)}>{t('pages.entry.new_page')}</button>}
      {!dashboard && page && !template && (
        <button class="text-btn seo-trigger" disabled={busy} onClick={() => inspect(false)}>{t('pages.entry.seo')}</button>
      )}
      {!dashboard && page && <button type="button" class="comments-trigger" ref={commentsButton}
        aria-label={t('pages.entry.comments')} title={t('pages.entry.comments')} aria-expanded={comments?.id === page.id}
        onClick={() => toggleComments()}>
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
          <path d="M5 4h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H9l-4 3v-3a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z" />
          <path d="M7 9h10M7 12h7" />
        </svg>
      </button>}
      {comments && page?.id === comments.id && <comments.View key={page.id} pageId={page.id}
        initialThread={comments.thread} onClose={() => { setComments(undefined); if (commentsButton.current?.offsetParent) commentsButton.current.focus(); else toMenu(); }}
        onReveal={() => setSection(t('pages.entry.canvas'))} />}
      {panel && page && page.id === panel.id && (
        <panel.View page={page} review={panel.review} saved={() => { mark(page.id); void h.pullPage?.(); }}
          close={() => show(undefined)} publish={(headers, also) => { show(undefined); publish('publish', headers, also); }} />
      )}
      {canPublish && (
        <button
          type="button"
          class="publish"
          disabled={!(writer || approver) || busy}
          aria-pressed={published}
          aria-busy={publishing}
          data-err={err ? '1' : undefined}
          title={err || verb + rest}
          onClick={() => inspect(true)}
        >
          {publishing ? t('pages.entry.publishing') : <>{verb}<span class="wide">{rest}</span></>}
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
            <button disabled={!writer} onClick={() => setOpen(true)}>{t('pages.entry.new_page')}</button>
            {page && !template && <button class="seo-menu" onClick={()=>inspect(false)}>{t('pages.entry.page_seo')}</button>}
            {page && writer && <button type="button" onClick={() => void readdress(false)}>{template ? t('pages.entry.rename') : t('pages.entry.rename_or_change_address')}</button>}
            {page?.slug && writer && <button type="button" onClick={() => void readdress(true)}>{t('pages.entry.make_home_page')}</button>}
            {page && <button type="button" onClick={() => toggleComments()}>{t('pages.entry.comments')}</button>}
            <MediaButton />
            <VersionsButton />
          </>}
          {published && live && !template && <live.ViewLive key={page.id + page.publishedAt} id={page.id} />}
          {published && (
            <button
              type="button"
              class="text-btn"
              disabled={!live || busy}
              aria-busy={unpublishing}
              onClick={() => live!.leave(page!.id, 'unpublish', page!.siteId).then(go => go && publish('unpublish'), e => setNote(message(e)))}
            >
              {unpublishing ? t('pages.entry.unpublishing') : t('pages.entry.unpublish')}
            </button>
          )}
          <button type="button" class="account-trigger" onClick={openAccount} aria-haspopup="dialog">
            {failed ? t('pages.entry.retry_account') : t('pages.entry.account')}
          </button>
          <button type="button" class="text-btn sign-out" disabled={signingOut || busy} onClick={signOut}>
            {t('pages.entry.sign_out')}
          </button>
        </div>
      </div>
      {live && <live.Live result={result} close={() => setResult(undefined)} />}
      {Account && <Account close={() => setAccount(null)} />}
      {open && <NewPageDialog dashboard={dashboard} onClose={() => setOpen(false)} />}
    </>
  );
}

/** Top-bar publish or unpublish. Flushes saves first and records the result on the store. */
export function publishCurrent(action: PublishAction, headers?: Record<string, string>, also?: string[]): Promise<Outcome> {
  const h = host();
  const page = h.store.getState().page;
  return runPublish({
    allowed: can('publish'),
    headers,
    also,
    action,
    page: page ? { id: page.id, publishedAt: page.publishedAt } : null,
    flush: () => h.flushPersist(),
    sticky: () => h.saveError(),
    cookie: document.cookie,
    post: fetch,
    setPublished: (id, at) => h.store.setPublished(id, at),
    revision: () => h.pageRevision?.(),
    pull: async () => {
      const before = h.store.getState().page?.root;
      await h.pullPage?.();
      return h.store.getState().page?.root === before;
    },
  });
}

export function NewPageDialog({ onClose, dashboard, initialLayout = 'blank' }: { initialLayout?: string; onClose: () => void; dashboard?: boolean }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [layout, setLayout] = useState(initialLayout);
  const [title, setTitle] = useState('');
  const [slug, setSlug] = useState('');
  const [edited, setEdited] = useState(false);
  const errors = useFieldErrors();
  const [busy, setBusy] = useState(false);
  const { mayClose, done } = useUnsaved(!!title.trim() || edited);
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
          load: (next) => {
            done();
            if (dashboard) {
              location.assign('?page=' + encodeURIComponent(next.id));
              return;
            }
            return showPage(next, 'push');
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
          <button type="button" class="icon-btn" aria-label={t('pages.entry.close_new_page')} disabled={busy} onClick={dismiss}>
            ×
          </button>
        </header>
        <form class="page-form" onSubmit={submit}>
          <label class="field">
            {t('pages.entry.title')}
            <input
              aria-label={t('pages.entry.page_title')}
              value={title}
              onInput={(e) => { errors.clear(); setTitle(e.currentTarget.value); }}
              {...errors.at('title')}
            />
          </label>
          {errors.note('title')}
          <label class="field">
            {t('pages.entry.page_path')}
            <input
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
            {slugProblem ?? (spelled ? t('pages.entry.made_from_the_title') : shown ? '/' + shown : t('pages.entry.homepage'))}
          </small>}
          <fieldset class="layout-options" disabled={busy}>
            <legend>{t('pages.entry.starting_layout')}</legend>
            {['blank', 'article', 'landing'].map(value => <label key={value} class={value}>
              <input type="radio" name="layout" checked={layout === value} onChange={() => setLayout(value)} />
              <span>{LAYOUTS[value]}</span>
            </label>)}
          </fieldset>
          {errors.rest()}
          <button type="submit" class="publish" disabled={busy}>
            {busy ? t('pages.entry.creating') : t('pages.entry.create')}
          </button>
        </form>
    </dialog>
  );
}
