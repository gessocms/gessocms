import { messageOf } from '../api/message';
import type { ComponentChildren, ComponentType } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { building, useBuildMode } from '../pages/mode';
import { canvasWidth } from '../state/device';
import { can, canEdit } from '../state/role';
import { fitDevice, shownRoot } from '../state/store';
import type { GessoHost, Node, Page } from '../state';
import { boundTree, canPlug, loadBound, type Bound, type Trial } from './bound';
import type { Anchor } from '../panels/design/anchor';
import type { Port } from '../layers/act';
import { emptyText } from '../layers/empty';
import { changes } from './changes';
import { openFrame } from './document';
import { ours } from './keys';
import type { Act } from './stage';
import { loadParts, partIds, withParts } from '../parts/parts';
import { mainSource, sourceName } from './names';
import { loadSite } from './site';
import { t } from '../words';

/** Dashboard section that edits each part of the page that is not in its own tree. */
const SECTIONS: Record<string, string> = {
  header: 'Components',
  nav: 'Navigation',
  'site-header': 'Navigation',
  'site-footer': 'Navigation',
  footer: 'Components',
  extension: 'Plugins',
};
/** The regions that lead somewhere for this person. */
const opens = () => [
  ...(can('design') ? ['header', 'footer'] : []),
  ...(can('publish') ? ['nav', 'site-header', 'site-footer'] : []),
  ...(can('manageSettings') ? ['extension'] : []),
];
/** Longest the first paint waits for the theme, header and footer, so the page does not jump. */
const HOLD_MS = 800;
const REFRESH_MS = 1500;
/** What the bindings show is asked for once a run of edits, such as a drag, has paused. */
const ASK_MS = 80;
const TRIAL = 'gesso:trial:';

let preview: { root: Node; marks: string[] } | null = null;
let generation = 0;
let changed = () => {};

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('canvas.Canvas.gesso_not_booted'));
  return h;
}

function setPreview(next: typeof preview) {
  preview = next;
  generation += 1;
  changed();
}

{
  const h = globalThis.__gesso;
  if (h) {
    h.setPreview = (root, marks) => setPreview({ root, marks });
    h.clearPreview = () => setPreview(null);
  }
}

/** A picture that comes from another site, in the tree or in a formatted text. */
const ELSEWHERE = /("(src|poster)":"|<img[^>]*?src=\\")(https?:)?\/\//i;

type Menu = typeof import('../panels/design/BindMenu').BindMenu;

function loadMenu(): Promise<{ BindMenu: Menu }> {
  const url = './bind.js';
  return import.meta.env.DEV ? import('../panels/design/BindMenu') : import(/* @vite-ignore */ url);
}

function loadNight(): Promise<typeof import('./night')> {
  const url = './night.js';
  return import.meta.env.DEV ? import('./night') : import(/* @vite-ignore */ url);
}

function loadAsks(): Promise<typeof import('./Asks')> {
  const url = './asks.js';
  return import.meta.env.DEV ? import('./Asks') : import(/* @vite-ignore */ url);
}

function loadAct(): Promise<typeof import('../layers/act')> {
  const url = './act.js';
  return import.meta.env.DEV ? import('../layers/act') : import(/* @vite-ignore */ url);
}

function loadBench(): Promise<typeof import('./Bench')> {
  const url = './bench.js';
  return import.meta.env.DEV ? import('./Bench') : import(/* @vite-ignore */ url);
}

function loadBar(): Promise<typeof import('./TemplateBar')> {
  const url = './templateBar.js';
  return import.meta.env.DEV ? import('./TemplateBar') : import(/* @vite-ignore */ url);
}

export function Canvas() {
  const { store, useDoc, findNode } = host();
  const device = useDoc((s) => s.device);
  const build = useBuildMode();
  const wide = useDoc((s) => s.wide);
  const zoom = useDoc((s) => s.zoom);
  /** A page that stands for others: the design of posts, or a shared part. */
  const template = useDoc((s) => (s.page?.kind === 'item_template' || s.page?.kind === 'part' ? s.page.id : ''));
  const shared = useDoc((s) => s.page?.kind === 'part');
  const [asked, setAsked] = useState<ComponentChildren>(null);
  const [Deeds, setDeeds] = useState<ComponentType | null>(null);
  const [Bar, setBar] = useState<ComponentType | null>(null);
  const [Bench, setBench] = useState<ComponentType | null>(null);
  /** The app whose draft is shown without the pictures it takes from other sites. */
  const [unread, setUnread] = useState('');
  /** Whether the sheet shows a page yet. */
  const [drawn, setDrawn] = useState(false);
  const slotRef = useRef<HTMLDivElement>(null);
  const fitRef = useRef<HTMLDivElement>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);
  const openRef = useRef(() => {});
  /** How much smaller than life the page is shown. */
  const scaleRef = useRef(1);
  const postScale = () => iframeRef.current?.contentWindow?.postMessage({ type: 'gesso:scale', scale: scaleRef.current }, '*');
  const [menu, setMenu] = useState<{ View: ComponentType<Parameters<Menu>[0]>; props: Parameters<Menu>[0] } | null>(null);

  // The page is laid out at the real width of the device and then scaled to fit, so a narrow
  // window does not show the phone layout under the Desktop button.
  // Before the first paint, or the sheet would jump.
  useLayoutEffect(() => {
    const slot = slotRef.current!;
    const fit = fitRef.current!;
    const size = () => {
      const style = getComputedStyle(slot);
      const room = slot.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      const width = wide || canvasWidth(device);
      const scale = (build && zoom) || Math.min(1, room / width) || 1;
      fit.style.width = width * scale + 'px';
      const page = iframeRef.current!.style;
      page.width = wide ? wide + 'px' : '';
      page.height = 100 / scale + '%';
      page.transform = scale === 1 ? '' : `scale(${scale})`;
      slot.classList.toggle('is-larger', width * scale > room + 1);
      scaleRef.current = scale;
      if (store.getState().scale !== scale) store.set({ scale });
      postScale();
    };
    size();
    const watch = new ResizeObserver(size);
    watch.observe(slot);
    return () => watch.disconnect();
  }, [device, wide, zoom, build]);

  useEffect(() => {
    if (build && can('design') && !Bench) loadBench().then((m) => setBench(() => m.Bench), () => {});
  }, [build]);

  useEffect(() => {
    setBar(null);
    if (template) loadBar().then((m) => setBar(() => (shared ? m.PartBar : m.TemplateBar)), () => {});
  }, [template]);

  useEffect(() => {
    const fit = () => fitDevice(store, innerWidth);
    fit();
    addEventListener('resize', fit);
    return () => removeEventListener('resize', fit);
  }, []);

  useEffect(() => {
    const iframe = iframeRef.current;
    if (!iframe) return;
    let ready = false;
    let lastTree: Node | null | undefined;
    let lastSel: unknown;
    let lastGen = -1;
    let lastBound: Bound | null | undefined;
    let sitePage = '';
    let site: Record<string, unknown> | null = null;
    let request = new AbortController();
    let held: ReturnType<typeof setTimeout> | undefined;
    let refresh: ReturnType<typeof setTimeout> | undefined;
    let boundKey = '';
    let asking = new AbortController();
    let ask: ReturnType<typeof setTimeout> | undefined;
    let partKey = '';
    let reading = new AbortController();
    /** The last edit and the last selection made on the canvas that have arrived here. */
    let heard = 0;
    let picks = 0;
    let echo = false;
    /** What the first paint of a page still waits for. */
    let waits = 0;

    /** Who waits to know where a block is. */
    const places = new Map<string, (at: Anchor) => void>();

    const post = (message: unknown) => iframe.contentWindow?.postMessage(message, '*');

    const release = () => {
      clearTimeout(held);
      held = undefined;
      waits = 0;
      send();
    };
    const arrived = () => {
      if (held && --waits <= 0) release();
    };

    /** Read what surrounds the page, again when something else may have changed it. */
    const readSite = (page: string, again = false) => {
      if (page === sitePage && !again) return;
      sitePage = page;
      request.abort();
      const { signal } = (request = new AbortController());
      void loadSite(page, signal).then((next) => {
        if (signal.aborted) return;
        if (next) {
          site = next;
          post({ type: 'gesso:site', site });
          lastShown = undefined;
        }
        arrived();
      });
    };

    /** Read what the bindings show when they, or the item to show, change. */
    const readBound = (tree: Node, again = false) => {
      const { page, trial = {}, bound } = store.getState();
      if (!page) return;
      const slim = boundTree(tree);
      const template = page.kind === 'item_template';
      const key = slim || template ? JSON.stringify([page.id, slim, trial]) : '';
      if (key === boundKey && !again) return;
      const first = !boundKey.startsWith(`["${page.id}"`);
      boundKey = key;
      clearTimeout(ask);
      asking.abort();
      if (!key) {
        if (bound) store.set({ bound: null });
        return arrived();
      }
      const { signal } = (asking = new AbortController());
      ask = setTimeout(
        () =>
          void loadBound(page.id, tree, trial, signal).then((next) => {
            if (signal.aborted) return;
            // Without an answer, what was shown before stays.
            if (next) store.set({ bound: next });
            else boundKey = '';
            arrived();
          }),
        first ? 0 : ASK_MS,
      );
    };

    /** Read the shared parts on the page when there are others. */
    const readParts = (tree: Node, site: string, lang?: string) => {
      const ids = partIds(tree);
      const key = ids.length ? [site, lang, ...ids.sort()].join() : '';
      if (key === partKey) return;
      partKey = key;
      reading.abort();
      if (!key) return arrived();
      const { signal } = (reading = new AbortController());
      loadParts(site, ids, signal, lang).then(
        (all) => {
          if (signal.aborted) return;
          store.set({ parts: Object.fromEntries(all.map((part) => [part.id, part])) });
          arrived();
        },
        () => {
          if (signal.aborted) return;
          // Asked again with the next edit.
          partKey = '-';
          arrived();
        },
      );
    };

    /** Another page: nothing of the last one may show on it. */
    const opened = (page: string) => {
      let trial: Trial = {};
      try {
        trial = JSON.parse(sessionStorage.getItem(TRIAL + page) ?? '{}');
      } catch {
        /* Start with the newest item. */
      }
      // A link can name the item to show, such as the one somebody was just editing.
      const url = new URL(location.href);
      const item = url.searchParams.get('as');
      if (item) {
        trial = { item };
        url.searchParams.delete('as');
        history.replaceState(history.state, '', url);
      }
      clearTimeout(held);
      held = setTimeout(release, HOLD_MS);
      waits = 3;
      lastPage = page;
      boundKey = '-';
      partKey = '-';
      store.set({ bound: null, trial, parts: undefined });
    };

    /** What only dark mode, a page that is read the other way and the state being worked on need. It is worked out while they are shown. */
    let lastShown: unknown;
    let lastNight: Node | null | undefined;
    let shownBefore = false;
    const sendShown = () => {
      const { shown, parts = none } = store.getState();
      const tree = shownRoot(store.getState());
      const turned = site?.mirrored === true;
      const dark = !!shown?.dark;
      if (!ready || !(shown || shownBefore || turned) || (shown === lastShown && (!(dark || turned) || tree === lastNight))) return;
      lastShown = shown;
      lastNight = tree;
      shownBefore = !!shown || turned;
      const { names, ...rest } = shown ?? {};
      if (!tree || !((dark && names) || turned)) return post({ type: 'gesso:shown', ...rest });
      void loadNight().then((m) => {
        if (store.getState().shown !== shown) return;
        const around = ['before', 'after'].flatMap((at) => (Array.isArray(site?.[at]) ? site[at] : [])) as { node?: Node }[];
        const all = [withParts(tree, parts), ...around.flatMap(({ node }) => node ?? [])];
        post({ type: 'gesso:shown', ...rest, night: m.besides(all, dark ? names : undefined, turned) });
      }, () => {});
    };

    /** Drafts that nobody has read ask no other computer for anything, until somebody wants their pictures. */
    let closed = false;
    const reopen = (shut: boolean) => {
      if (shut === closed) return;
      closed = shut;
      ready = false;
      openFrame(iframe, shut);
    };
    openRef.current = () => {
      setUnread('');
      reopen(false);
    };

    let lastPage = '';
    let lastTrial: Trial | undefined;
    let lastParts: unknown;
    const none = {};
    let lastAlso: unknown;
    let lastRulers: unknown = false;
    /** What else is chosen, for the tools of Build. */
    const sendAlso = (again = false) => {
      const { also, rulers = false } = store.getState();
      if (!again && also === lastAlso && rulers === lastRulers) return;
      [lastAlso, lastRulers] = [also, rulers];
      post({ type: 'gesso:also', ids: also ?? [], rulers });
    };
    const send = () => {
      if (!ready) return;
      sendShown();
      sendAlso();
      const { page, selection, bound, trial, parts = none } = store.getState();
      if (page?.siteId && page.id !== lastPage) {
        const by = page.standing?.unreadBy;
        setUnread(by && ELSEWHERE.test(JSON.stringify(page.root)) ? by : '');
        reopen(!!by);
        return opened(page.id);
      }
      const tree = preview?.root ?? shownRoot(store.getState()) ?? null;
      const marks = preview?.marks ?? [];
      const node = page && selection ? findNode(page.root, selection) : undefined;
      const plug =
        page && node && can('design') && !preview && canPlug(page, node) ? sourceName(mainSource(node)) || t('canvas.Canvas.connect') : '';
      if (page?.siteId && trial !== lastTrial) {
        lastTrial = trial;
        try {
          sessionStorage.setItem(TRIAL + page.id, JSON.stringify(trial ?? {}));
        } catch {
          /* Private browsing: it is remembered until the page closes. */
        }
        if (tree) readBound(tree);
      }
      if (tree !== lastTree || generation !== lastGen || bound !== lastBound || parts !== lastParts) {
        const edited = tree !== lastTree || generation !== lastGen;
        if (tree && page?.siteId) {
          readSite(page.id);
          readParts(tree, page.siteId, page.lang);
          if (edited) readBound(tree);
        }
        if (held) return;
        // Reading a whole page takes longer than drawing one new letter.
        const news =
          tree && lastTree && parts === lastParts
            ? { changed: changes(lastTree, tree).map(([at, node, own]) => [at, withParts(node, parts), own]), ...(bound !== lastBound && { bound }) }
            : { tree: tree && withParts(tree, parts), bound };
        lastTree = tree;
        lastSel = selection;
        lastGen = generation;
        lastBound = bound;
        lastParts = parts;
        // A suggestion is drawn like a version in the history: its words are marked, so nobody writes in them.
        post({ type: 'gesso:tree', ...news, selection, marks, preview: !!preview, dyed: !!preview, editable: canEdit() && !preview, design: can('design'), ai: globalThis.__gesso?.ai === true, opens: opens(), plug, heard, echo, picks });
        if (page) startWriting(page);
        if (tree) setDrawn(true);
        // Plugin output, such as a table of contents, is built from the saved page.
        if (page && edited && tree && site?.extras) {
          clearTimeout(refresh);
          refresh = setTimeout(() => void host().flushPersist().then(() => readSite(page.id, true), () => {}), REFRESH_MS);
        }
        return;
      }
      if (selection !== lastSel) {
        lastSel = selection;
        post({ type: 'gesso:sel', id: selection, plug, picks });
      }
    };

    /** From the window of the canvas to the window around it. */
    const anchorAt = (x: number, y: number, height: number, above = 24, width?: number): Anchor => {
      const frame = iframe.getBoundingClientRect();
      const scale = frame.width / iframe.offsetWidth || 1;
      // A block taller than the window has its menu inside the window all the same.
      const at = (n: number) => Math.min(Math.max(frame.top + n * scale, frame.top), innerHeight - 40);
      const left = frame.left + x * scale;
      return { left, top: at(y - above), bottom: at(y + Math.min(height, 48)), ...(width && { right: left + width * scale }) };
    };
    const port: Port = {
      write(id, sample = false) {
        dispatchEvent(new Event('gesso:canvas'));
        iframe.focus();
        post({ type: 'gesso:write', id, sample });
      },
      where: (id) =>
        new Promise((done) => {
          const middle = setTimeout(() => (places.delete(id), done(anchorAt(24, iframe.offsetHeight / 3, 0))), 1000);
          places.set(id, (at) => (clearTimeout(middle), places.delete(id), done(at)));
          post({ type: 'gesso:where', id });
        }),
      anchor: (x, y) => anchorAt(x, y, 0, 0),
      focus() {
        dispatchEvent(new Event('gesso:canvas'));
        iframe.focus();
        post({ type: 'gesso:focus' });
      },
    };
    const act = (asked: Act) =>
      void loadAct().then(
        (m) => {
          setDeeds(() => m.Deeds);
          m.act(asked, port);
        },
        () => setAsked(<p class="canvas-note" role="alert">{t('canvas.Canvas.this_could_not_be_opened')}<button type="button" class="g-btn g-btn--quiet" onClick={() => setAsked(null)}>{t('canvas.Canvas.close')}</button></p>),
      );
    host().act = act;
    host().write = port.write;

    /**
     * A page that was made a moment ago opens ready to write. The search, and the list of what is
     * left to do, lead to the block that has the words, with the cursor in them.
     */
    const startWriting = (page: Page) => {
      const url = new URL(location.href);
      const block = url.searchParams.get('block');
      if (!(block || url.searchParams.has('write')) || url.searchParams.get('page') !== page.id) return;
      url.searchParams.delete('write');
      url.searchParams.delete('block');
      history.replaceState(history.state, '', url);
      if (block) {
        if (!findNode(page.root, block)) return;
        store.select(block);
        return void (canEdit() && port.write(block));
      }
      const words = canEdit() && emptyText(page.root);
      if (words) port.write(words);
    };
    const mode = () => post({ type: 'gesso:mode', direct: !building() });
    addEventListener('hashchange', mode);
    const finish = () => post({ type: 'gesso:done' });
    addEventListener('gesso:done', finish);
    /** The styles of the site are others now. */
    const restyle = () => readSite(sitePage, true);
    addEventListener('gesso:look', restyle);
    /** One key leads from the page to what puts it online, and from there back to the page. */
    const goal = () => document.querySelector<HTMLElement>('.topbar > .publish') ?? document.querySelector<HTMLElement>('.topbar > .view-page');
    const toBar = () => goal()?.focus();
    const jump = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || !(e.metaKey || e.ctrlKey) || e.defaultPrevented || document.querySelector('dialog[open], [role=dialog]')) return;
      e.preventDefault();
      if (document.activeElement !== goal()) return toBar();
      port.focus();
    };
    addEventListener('keydown', jump);
    /** Where the focus is: somebody types there, it is about a block, or neither. */
    const placeOf = (el: EventTarget | null) =>
      !(el instanceof HTMLElement) || document.querySelector('dialog[open], [role=dialog]') ? '' : el.isContentEditable || el.closest('input:not([type=checkbox],[type=radio]), textarea, select') ? 'field'
        : el.matches('[data-layer-id]') || (el === document.body && store.getState().selection) ? 'layer' : 'page';
    const builds = () => building() && can('design');
    const press = (e: KeyboardEvent) => {
      const place = store.getState().page && placeOf(e.target);
      const keys = place && ours(e, place, builds());
      // Words that are marked are what somebody copies.
      if (!keys || (/^mod\+[cx]$/.test(keys) && !(getSelection()?.isCollapsed ?? true)) || (e.target === document.body && /^(enter|escape)$/.test(keys))) return;
      e.preventDefault();
      act({ what: 'key', keys });
    };
    addEventListener('keydown', press);
    const pasteBlock = (e: ClipboardEvent) => {
      const html = e.clipboardData?.getData('text/html') ?? '';
      if (e.defaultPrevented || !html.includes('data-gesso') || !/layer|page/.test(placeOf(e.target))) return;
      e.preventDefault();
      act({ what: 'paste', id: store.getState().selection, html });
    };
    addEventListener('paste', pasteBlock);
    const rowMenu = (e: MouseEvent) => {
      const id = builds() && e.target instanceof Element && e.target.closest<HTMLElement>('[data-layer-id]')?.dataset.layerId;
      if (!id || id === store.getState().page?.root.id) return;
      e.preventDefault();
      act({ what: 'menu', id, x: e.clientX, y: e.clientY, outside: true });
    };
    addEventListener('contextmenu', rowMenu);
    const onMsg = (e: MessageEvent) => {
      if (e.source !== iframe.contentWindow) return;
      const data = e.data;
      if (!data || typeof data !== 'object') return;
      const type = (data as { type?: unknown }).type;
      if (type === 'gesso:ready') {
        mode();
        postScale();
        heard = picks = 0;
        ready = true;
        lastTree = undefined;
        if (site) post({ type: 'gesso:site', site });
        lastShown = lastAlso = lastRulers = undefined;
        send();
        return;
      }
      if (type === 'gesso:select') {
        const { id, n } = data as { id?: unknown; n?: unknown };
        picks = typeof n === 'number' ? n : 0;
        if (typeof id === 'string') store.select(id);
        return;
      }
      if (type === 'gesso:edit') {
        const { id, text, whole, n } = data as { id?: unknown; text?: unknown; whole?: unknown; n?: unknown };
        heard = typeof n === 'number' ? n : 0;
        echo = true;
        if (typeof id === 'string' && typeof text === 'string') globalThis.__gesso?.applyTextEdit?.(id, text, whole === true);
        echo = false;
        return;
      }
      if (type === 'gesso:unwritable') {
        setAsked(
          <p class="canvas-note" role="alert">
            {t('canvas.Canvas.the_tools_for_formatted_text')}
            <button type="button" class="g-btn g-btn--quiet" onClick={() => setAsked(null)}>{t('canvas.Canvas.close')}</button>
          </p>,
        );
        return;
      }
      if (type === 'gesso:undo') {
        if ((data as { redo?: unknown }).redo === true) store.redo();
        else store.undo();
        return;
      }
      if (type === 'gesso:ask') {
        const { n, ...ask } = data as { n?: unknown; what?: unknown; file?: unknown };
        const answer = (reply: object) => {
          if (ask.what !== 'upload') setAsked(null);
          post({ type: 'gesso:answer', n, ...reply });
        };
        loadAsks().then(
          (m) => m.answer(ask, setAsked, answer),
          () => answer({ error: t('canvas.Canvas.this_could_not_be_opened') }),
        );
        return;
      }
      if (type === 'gesso:go') return toBar();
      if (type === 'gesso:editing') dispatchEvent(new CustomEvent('gesso:writing', { detail: typeof (data as { id?: unknown }).id === 'string' }));
      if (type === 'gesso:editing' && typeof (data as { id?: unknown }).id !== 'string') {
        // The element still shows what was typed. Draw what was stored, or undone meanwhile.
        lastTree = undefined;
        send();
        return;
      }
      if (type === 'gesso:act') {
        const { type: _, ...asked } = data as { type: string } & Act;
        if (asked.what === 'at') places.get(asked.id)?.(anchorAt(asked.x, asked.y, asked.height, 0, asked.width));
        else if (asked.what === 'bench') sendAlso(true);
        else act(asked);
        return;
      }
      if (type === 'gesso:plug') {
        const { id, x, y, height } = data as { id?: unknown; x?: unknown; y?: unknown; height?: unknown };
        if (typeof id !== 'string' || typeof x !== 'number' || typeof y !== 'number' || typeof height !== 'number') return;
        const anchor = anchorAt(x, y, height);
        loadMenu().then((m) => setMenu({ View: m.BindMenu, props: { id, anchor, close: () => setMenu(null) } }), () => {});
        return;
      }
      if (type === 'gesso:open') {
        const { region, part } = data as { region?: unknown; part?: unknown };
        const section = SECTIONS[String(region)];
        if (!section) return;
        // Its words are for every editor. The list of all parts is not.
        const at = region === 'site-footer' ? '&at=footer' : region === 'site-header' ? '&at=header' : '';
        const to = typeof part === 'string' && part ? `?page=${encodeURIComponent(part)}&from=${encodeURIComponent(store.getState().page?.id ?? '')}#edit` : '?tab=' + section + at;
        void host().flushPersist().then(
          () => location.assign(to),
          (e: unknown) => alert(messageOf(e)),
        );
        return;
      }
      if (type === 'gesso:link') {
        const cur = (data as { href?: unknown }).href;
        post({ type: 'gesso:link', href: prompt(t('canvas.Canvas.link'), typeof cur === 'string' ? cur : '') });
      }
    };

    // Items, theme or navigation may have changed in another tab.
    const onShow = () => {
      const { page } = store.getState();
      if (document.visibilityState !== 'visible' || !page?.siteId || !ready || held) return;
      readSite(page.id, true);
      readBound(preview?.root ?? page.root, true);
    };

    window.addEventListener('message', onMsg);
    document.addEventListener('visibilitychange', onShow);
    addEventListener('gesso:went', onShow);
    openFrame(iframe);
    const unsub = store.subscribe(send);
    changed = send;
    return () => {
      removeEventListener('hashchange', mode);
      removeEventListener('gesso:done', finish);
      removeEventListener('gesso:look', restyle);
      removeEventListener('keydown', jump);
      removeEventListener('keydown', press);
      removeEventListener('paste', pasteBlock);
      removeEventListener('contextmenu', rowMenu);
      window.removeEventListener('message', onMsg);
      document.removeEventListener('visibilitychange', onShow);
      removeEventListener('gesso:went', onShow);
      request.abort();
      clearTimeout(held);
      clearTimeout(refresh);
      clearTimeout(ask);
      asking.abort();
      unsub();
      changed = () => {};
    };
  }, []);

  return (
    <>
      {template && Bar && <Bar key={template} />}
      <div class="slot slot-canvas" ref={slotRef}>
        {device !== 'desktop' && !build && <p class="screens-note">{t('canvas.Canvas.changes_apply_to_all_screens')}</p>}
        <div class={drawn ? 'canvas-fit' : 'canvas-fit is-waiting'} aria-busy={!drawn} ref={fitRef}>
          <iframe
            ref={iframeRef}
            class="canvas-frame"
            title={t('canvas.Canvas.page_canvas')}
            sandbox="allow-scripts"
            referrerpolicy="no-referrer"
            allow=""
          />
        </div>
        {unread && (
          <p class="canvas-note" role="status">
            {t('canvas.Canvas.unread', { app: unread })}
            <button type="button" class="g-button g-button--secondary" onClick={() => openRef.current()}>{t('canvas.Canvas.load_pictures')}</button>
          </p>
        )}
        {menu && <menu.View {...menu.props} />}
        {asked}
        {Deeds && <Deeds />}
      </div>
      {build && Bench && <Bench />}
    </>
  );
}
