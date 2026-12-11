import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { saveError, subscribeSaveError } from '../api/persist';
import { Canvas } from '../canvas/Canvas';
import { AiSlot } from '../panels/ai/AiSlot';
import { DesignSlot } from '../panels/design/DesignSlot';
import { isDocUndoTarget, isRecord, store, useDoc } from '../state';
import { Tabs } from './Tabs';
import { TopBar } from './TopBar';

function isPanel(v: unknown): v is ComponentType {
  return typeof v === 'function';
}

/** On-demand Content tab. Production loads assets/content.js by URL, like sign-in. */
function ContentSlot() {
  const [Panel, setPanel] = useState<ComponentType | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    const url = './content.js';
    const load = (): Promise<unknown> =>
      import.meta.env.DEV ? import('../panels/content/ContentPanel') : import(/* @vite-ignore */ url);
    load().then(
      (mod) => {
        if (!live) return;
        const panel = isRecord(mod) ? mod.ContentPanel : undefined;
        if (isPanel(panel)) setPanel(() => panel);
        else setFailed(true);
      },
      () => {
        if (live) setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  if (failed) return <p class="load-error" role="alert">Couldn't load Content.</p>;
  if (!Panel) return <p class="slot-label">Content</p>;
  return <Panel />;
}

/** Layer tree. Production loads assets/layers.js so it stays out of the initial bundle. */
function LayersSlot() {
  const [Panel, setPanel] = useState<ComponentType | null>(null);
  useEffect(() => {
    let live = true;
    const url = './layers.js';
    const load = (): Promise<unknown> =>
      import.meta.env.DEV ? import('../layers/LayersPanel') : import(/* @vite-ignore */ url);
    load().then(
      (mod) => {
        if (!live) return;
        const panel = isRecord(mod) ? mod.LayersPanel : undefined;
        if (isPanel(panel)) setPanel(() => panel);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return Panel ? <Panel /> : null;
}

export function Shell({ error }: { error: string | null }) {
  const pageName = useDoc((s) => s.page?.name ?? '');
  const [saveErr, setSaveErr] = useState(saveError);
  useEffect(() => subscribeSaveError(() => setSaveErr(saveError())), []);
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
        <LayersSlot />
      </aside>
      <main class="canvas" aria-label="Canvas">
        {error ? (
          <p class="load-error" role="alert">{error}</p>
        ) : (
          <>
            {saveErr && <p class="load-error" role="alert">{saveErr}</p>}
            <Canvas />
          </>
        )}
      </main>
      <aside class="panel" aria-label="Inspector">
        <Tabs panels={{ design: <DesignSlot />, content: <ContentSlot />, ai: <AiSlot /> }} />
      </aside>
    </div>
  );
}
