import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { saveError, subscribeSaveError } from '../api/persist';
import { CanvasSlot } from '../canvas/CanvasSlot';
import { LayersPanel } from '../layers/LayersPanel';
import { useBuildMode } from '../pages/mode';
import '../panels/design/design.css';
import { store, useDoc } from '../state';
import { handleDocZ } from '../state/keys';
import { TopBar } from './TopBar';

function Inspector() {
  const [View, setView] = useState<ComponentType | null>(null);
  const [failed, fail] = useState(false);
  useEffect(() => {
    const url = './inspector.js';
    void (import.meta.env.DEV ? import('./BuildInspector') : import(/* @vite-ignore */ url))
      .then(m => setView(() => m.BuildInspector), () => fail(true));
  }, []);
  return View ? <View /> : <p>{failed ? 'Couldn’t load the inspector.' : 'Opening inspector…'}</p>;
}

export function Shell({ error }: { error: string | null }) {
  const build = useBuildMode();
  const pageName = useDoc((s) => s.page?.name ?? '');
  const [saveErr, setSaveErr] = useState(saveError);
  useEffect(() => subscribeSaveError(() => setSaveErr(saveError())), []);
  return (
    <div class={build ? 'shell' : 'shell writing'}>
      <TopBar pageName={pageName} />
      <aside class="layers" aria-label={build ? 'Layers' : 'Page content'}>
        <LayersPanel />
      </aside>
      <main class="canvas" aria-label="Canvas">
        {error ? (
          <p class="load-error" role="alert">{error}</p>
        ) : (
          <>
            {saveErr && <p class="load-error" role="alert">{saveErr}</p>}
            <CanvasSlot />
          </>
        )}
      </main>
      <aside class="panel" aria-label="Inspector">
        {build && <Inspector />}
      </aside>
    </div>
  );
}

addEventListener('keydown', (e) => {
  handleDocZ(e, store);
});
