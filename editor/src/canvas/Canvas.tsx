import { building } from '../pages/mode';
import { useEffect, useRef } from 'preact/hooks';
import { canEdit, store } from '../state';
import { getPreview, previewGeneration, subscribePreview } from './preview';
import './canvas.css';

export function Canvas() {
  const iframeRef = useRef<HTMLIFrameElement>(null);

  useEffect(() => {
    const iframe = iframeRef.current;
    if (!iframe) return;
    let ready = false;
    let lastTree: unknown;
    let lastSel: unknown;
    let lastGen = -1;
    let dead = false;

    const send = () => {
      if (!ready) return;
      const win = iframe.contentWindow;
      if (!win) return;
      const preview = getPreview();
      const { page, selection } = store.getState();
      const tree = preview?.root ?? page?.root ?? null;
      const marks = preview?.marks ?? [];
      const gen = previewGeneration();
      if (tree !== lastTree || gen !== lastGen) {
        lastTree = tree;
        lastSel = selection;
        lastGen = gen;
        win.postMessage({ type: 'gesso:tree', tree, selection, marks, editable: canEdit() }, '*');
        return;
      }
      if (selection !== lastSel) {
        lastSel = selection;
        win.postMessage({ type: 'gesso:sel', id: selection }, '*');
      }
    };

    const mode = () => iframe.contentWindow?.postMessage({ type: 'gesso:mode', direct: !building() }, '*');
    addEventListener('hashchange', mode);
    const onMsg = (e: MessageEvent) => {
      if (e.source !== iframe.contentWindow) return;
      const data = e.data;
      if (!data || typeof data !== 'object') return;
      const type = (data as { type?: unknown }).type;
      if (type === 'gesso:ready') {
        mode();
        ready = true;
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
      if (type === 'gesso:link') {
        const cur = (data as { href?: unknown }).href;
        iframe.contentWindow?.postMessage(
          { type: 'gesso:link', href: prompt('Link', typeof cur === 'string' ? cur : '') },
          '*',
        );
      }
    };

    const onLoad = () => {
      ready = true;
      send();
    };

    window.addEventListener('message', onMsg);
    iframe.addEventListener('load', onLoad);
    const url = './frame.js';
    const load = (): Promise<{ FRAME_SRCDOC: string }> =>
      import.meta.env.DEV ? import('./frame') : import(/* @vite-ignore */ url);
    void load().then((m) => {
      if (!dead) iframe.srcdoc = m.FRAME_SRCDOC;
    });
    const unsub = store.subscribe(send);
    const unsubPreview = subscribePreview(send);
    return () => {
      removeEventListener('hashchange', mode);
      dead = true;
      window.removeEventListener('message', onMsg);
      iframe.removeEventListener('load', onLoad);
      unsub();
      unsubPreview();
    };
  }, []);

  return (
    <div class="slot slot-canvas">
      <iframe
        ref={iframeRef}
        class="canvas-frame"
        title="Page canvas"
        sandbox="allow-scripts"
        referrerpolicy="no-referrer"
        allow=""
      />
    </div>
  );
}
