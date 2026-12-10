import { useEffect, useRef } from 'preact/hooks';
import { store } from '../state';
import './canvas.css';

export function Canvas() {
  const iframeRef = useRef<HTMLIFrameElement>(null);

  useEffect(() => {
    const iframe = iframeRef.current;
    if (!iframe) return;
    let ready = false;
    let lastTree: unknown;
    let lastSel: unknown;
    let dead = false;

    const send = () => {
      if (!ready) return;
      const win = iframe.contentWindow;
      if (!win) return;
      const { page, selection } = store.getState();
      const tree = page?.root ?? null;
      if (tree !== lastTree) {
        lastTree = tree;
        lastSel = selection;
        win.postMessage({ type: 'gesso:tree', tree, selection }, '*');
        return;
      }
      if (selection !== lastSel) {
        lastSel = selection;
        win.postMessage({ type: 'gesso:sel', id: selection }, '*');
      }
    };

    const onMsg = (e: MessageEvent) => {
      if (e.source !== iframe.contentWindow) return;
      const data = e.data;
      if (!data || typeof data !== 'object') return;
      const type = (data as { type?: unknown }).type;
      if (type === 'gesso:ready') {
        ready = true;
        send();
        return;
      }
      if (type === 'gesso:select') {
        const id = (data as { id?: unknown }).id;
        if (typeof id === 'string') store.select(id);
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
    return () => {
      dead = true;
      window.removeEventListener('message', onMsg);
      iframe.removeEventListener('load', onLoad);
      unsub();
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
