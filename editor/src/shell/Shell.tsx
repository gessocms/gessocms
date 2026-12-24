import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { CanvasSlot } from '../canvas/CanvasSlot';
import { LayersPanel } from '../layers/LayersPanel';
import { useBuildMode } from '../pages/mode';
import '../panels/design/design.css';
import { can } from '../state/role';
import { store, useDoc } from '../state';
import { handleDocZ } from '../state/keys';
import { Failed } from './Failed';
import { TopBar } from './TopBar';
import { t } from '../words';

function Inspector() {
  const [View, setView] = useState<ComponentType | null>(null);
  const [failed, fail] = useState(false);
  useEffect(() => {
    const url = './inspector.js';
    void (import.meta.env.DEV ? import('./BuildInspector') : import(/* @vite-ignore */ url))
      .then(m => setView(() => m.BuildInspector), () => fail(true));
  }, []);
  return View ? <View /> : <p>{failed ? t('shell.Shell.couldnt_load_the_inspector') : t('shell.Shell.opening_inspector')}</p>;
}

export function Shell({ error, retry }: { error: string | null; retry: () => void }) {
  const build = useBuildMode();
  const pageName = useDoc((s) => s.page?.name ?? '');
  return (
    <div class={build ? 'shell' : 'shell writing'}>
      <TopBar pageName={pageName} />
      <aside class="layers" aria-label={build && can('design') ? t('shell.Shell.layers') : t('shell.Shell.page_content')}>
        {!error && <LayersPanel />}
      </aside>
      <main class="canvas" aria-label={t('shell.Shell.canvas')}>
        {error ? (
          <Failed retry={retry}>{error}</Failed>
        ) : (
          <CanvasSlot />
        )}
      </main>
      <aside class="panel" aria-label={t('shell.Shell.inspector')}>
        {build && <Inspector />}
      </aside>
    </div>
  );
}

addEventListener('keydown', (e) => {
  handleDocZ(e, store);
});
