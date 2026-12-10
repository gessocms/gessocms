import { Canvas } from '../canvas/Canvas';
import { LayersPanel } from '../layers/LayersPanel';
import { AiPanel } from '../panels/ai/AiPanel';
import { ContentPanel } from '../panels/content/ContentPanel';
import { DesignPanel } from '../panels/design/DesignPanel';
import { useDoc } from '../state';
import { Tabs } from './Tabs';
import { TopBar } from './TopBar';

export function Shell() {
  const { page } = useDoc();
  return (
    <div class="shell">
      <TopBar pageName={page?.name ?? ''} />
      <aside class="layers" aria-label="Layers">
        <LayersPanel />
      </aside>
      <main class="canvas" aria-label="Canvas">
        <Canvas />
      </main>
      <aside class="panel" aria-label="Inspector">
        <Tabs panels={{ design: <DesignPanel />, content: <ContentPanel />, ai: <AiPanel /> }} />
      </aside>
    </div>
  );
}
