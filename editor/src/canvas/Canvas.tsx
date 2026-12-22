import { useEffect, useRef } from 'preact/hooks';
import { building } from '../pages/mode';
import { canvasWidth } from '../state/device';
import { canEdit } from '../state/role';
import type { GessoHost, Node } from '../state';
import { openFrame } from './document';
import { listFields, loadSite } from './site';

/** Dashboard section that edits each part of the page that is not in its own tree. */
const SECTIONS: Record<string, string> = {
  header: 'Components',
  nav: 'Navigation',
  'site-header': 'Navigation',
  'site-footer': 'Navigation',
  footer: 'Components',
  extension: 'Plugins',
};
/** Longest the first paint waits for the theme, header and footer, so the page does not jump. */
const HOLD_MS = 800;
const REFRESH_MS = 1500;

let preview: { root: Node; marks: string[] } | null = null;
let generation = 0;
let changed = () => {};

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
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

export function Canvas() {
  const { store, useDoc } = host();
  const device = useDoc((s) => s.device);
  const slotRef = useRef<HTMLDivElement>(null);
  const fitRef = useRef<HTMLDivElement>(null);
  const iframeRef = useRef<HTMLIFrameElement>(null);

  // The page is laid out at the real width of the device and then scaled to fit, so a narrow
  // window does not show the phone layout under the Desktop button.
  useEffect(() => {
    const slot = slotRef.current!;
    const fit = fitRef.current!;
    const size = () => {
      const style = getComputedStyle(slot);
      const room = slot.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      const width = canvasWidth(device);
      const scale = Math.min(1, room / width) || 1;
      fit.style.width = width * scale + 'px';
      iframeRef.current!.style.height = 100 / scale + '%';
      iframeRef.current!.style.transform = scale < 1 ? `scale(${scale})` : '';
    };
    size();
    const watch = new ResizeObserver(size);
    watch.observe(slot);
    return () => watch.disconnect();
  }, [device]);

  useEffect(() => {
    if (innerWidth < 760 && store.getState().device === 'desktop') store.setDevice('mobile');
  }, []);

  useEffect(() => {
    const iframe = iframeRef.current;
    if (!iframe) return;
    let ready = false;
    let lastTree: unknown;
    let lastSel: unknown;
    let lastGen = -1;
    let siteKey = '';
    let site: Record<string, unknown> | null = null;
    let request = new AbortController();
    let held: ReturnType<typeof setTimeout> | undefined;
    let refresh: ReturnType<typeof setTimeout> | undefined;

    const post = (message: unknown) => iframe.contentWindow?.postMessage(message, '*');

    const release = () => {
      clearTimeout(held);
      held = undefined;
      send();
    };

    /** Read what surrounds the page again when the page or the fields it lists change. */
    const readSite = (tree: Node, again = false) => {
      const { page } = store.getState();
      if (!page?.siteId) return;
      const key = page.id + '?' + listFields(tree);
      if (key === siteKey && !again) return;
      if (!siteKey.startsWith(page.id + '?')) {
        clearTimeout(held);
        held = setTimeout(release, HOLD_MS);
      }
      siteKey = key;
      request.abort();
      const { signal } = (request = new AbortController());
      void loadSite(page.id, listFields(tree), signal).then((next) => {
        if (signal.aborted) return;
        if (next) {
          site = next;
          post({ type: 'gesso:site', site });
        }
        if (held) release();
      });
    };

    const send = () => {
      if (!ready) return;
      const { page, selection } = store.getState();
      const tree = preview?.root ?? page?.root ?? null;
      const marks = preview?.marks ?? [];
      if (tree !== lastTree || generation !== lastGen) {
        if (tree) readSite(tree);
        if (held) return;
        lastTree = tree;
        lastSel = selection;
        lastGen = generation;
        post({ type: 'gesso:tree', tree, selection, marks, editable: canEdit() });
        // Plugin output, such as a table of contents, is built from the saved page.
        if (tree && site?.extras) {
          clearTimeout(refresh);
          refresh = setTimeout(() => void host().flushPersist().then(() => readSite(tree, true), () => {}), REFRESH_MS);
        }
        return;
      }
      if (selection !== lastSel) {
        lastSel = selection;
        post({ type: 'gesso:sel', id: selection });
      }
    };

    const mode = () => post({ type: 'gesso:mode', direct: !building() });
    addEventListener('hashchange', mode);
    const onMsg = (e: MessageEvent) => {
      if (e.source !== iframe.contentWindow) return;
      const data = e.data;
      if (!data || typeof data !== 'object') return;
      const type = (data as { type?: unknown }).type;
      if (type === 'gesso:ready') {
        mode();
        ready = true;
        lastTree = undefined;
        if (site) post({ type: 'gesso:site', site });
        send();
        return;
      }
      if (type === 'gesso:select') {
        const id = (data as { id?: unknown }).id;
        if (typeof id === 'string') store.select(id);
        return;
      }
      if (type === 'gesso:edit') {
        const id = (data as { id?: unknown }).id;
        const text = (data as { text?: unknown }).text;
        if (typeof id === 'string' && typeof text === 'string') globalThis.__gesso?.applyTextEdit?.(id, text);
        return;
      }
      if (type === 'gesso:editing' && typeof (data as { id?: unknown }).id !== 'string') {
        // The element still shows what was typed. Draw what was stored, or undone meanwhile.
        lastTree = undefined;
        send();
        return;
      }
      if (type === 'gesso:open') {
        const section = SECTIONS[String((data as { region?: unknown }).region)];
        if (!section) return;
        void host().flushPersist().then(
          () => location.assign('?tab=' + section),
          (e: unknown) => alert(e instanceof Error ? e.message : 'Couldn’t save your edits.'),
        );
        return;
      }
      if (type === 'gesso:link') {
        const cur = (data as { href?: unknown }).href;
        post({ type: 'gesso:link', href: prompt('Link', typeof cur === 'string' ? cur : '') });
      }
    };

    // Items, theme or navigation may have changed in another tab.
    const onShow = () => {
      const root = store.getState().page?.root;
      if (document.visibilityState === 'visible' && root && ready) readSite(root, true);
    };

    window.addEventListener('message', onMsg);
    document.addEventListener('visibilitychange', onShow);
    openFrame(iframe);
    const unsub = store.subscribe(send);
    changed = send;
    return () => {
      removeEventListener('hashchange', mode);
      window.removeEventListener('message', onMsg);
      document.removeEventListener('visibilitychange', onShow);
      request.abort();
      clearTimeout(held);
      clearTimeout(refresh);
      unsub();
      changed = () => {};
    };
  }, []);

  return (
    <div class="slot slot-canvas" ref={slotRef}>
      <div class="canvas-fit" ref={fitRef}>
        <iframe
          ref={iframeRef}
          class="canvas-frame"
          title="Page canvas"
          sandbox="allow-scripts"
          referrerpolicy="no-referrer"
          allow=""
        />
      </div>
    </div>
  );
}
