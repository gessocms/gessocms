import { useEffect, useState } from 'preact/hooks';
import { Canvas } from '../canvas/Canvas';
import { LayersPanel } from '../layers/LayersPanel';
import { AiPanel } from '../panels/ai/AiPanel';
import { ContentPanel } from '../panels/content/ContentPanel';
import { isDocUndoTarget, store, useDoc } from '../state';
import { Tabs } from './Tabs';
import { TopBar } from './TopBar';
import '../panels/design/design.css';

type DesignFn = typeof import('../panels/design/DesignPanel').DesignPanel;

function DesignSlot() {
  const [Panel, setPanel] = useState<DesignFn | null>(null);
  useEffect(() => {
    const url = './design.js';
    const load = (): Promise<{ DesignPanel: DesignFn }> =>
      import.meta.env.DEV ? import('../panels/design/DesignPanel') : import(/* @vite-ignore */ url);
    void load().then((m) => setPanel(() => m.DesignPanel));
  }, []);
  return Panel ? <Panel /> : <p class="slot-label">Design</p>;
}

export function Shell({ error }: { error: string | null }) {
  const pageName = useDoc((s) => s.page?.name ?? '');
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'z') return;
      if (!isDocUndoTarget(e.target)) return;
      e.preventDefault();
      if (e.shiftKey) store.redo();
      else store.undo();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  return (
    <div class="shell">
      <TopBar pageName={pageName} />
      <aside class="layers" aria-label="Layers">
        <LayersPanel />
      </aside>
      <main class="canvas" aria-label="Canvas">
        {error ? <p class="load-error" role="alert">{error}</p> : <Canvas />}
      </main>
      <aside class="panel" aria-label="Inspector">
        <Tabs panels={{ design: <DesignSlot />, content: <ContentPanel />, ai: <AiPanel /> }} />
      </aside>
    </div>
  );
}
