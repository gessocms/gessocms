import { useEffect, useState } from 'preact/hooks';
import './canvas.css';

type CanvasFn = typeof import('./Canvas').Canvas;

export function CanvasSlot() {
  const [View, setView] = useState<CanvasFn | null>(null);
  useEffect(() => {
    const url = './canvas.js';
    const load = (): Promise<{ Canvas: CanvasFn }> =>
      import.meta.env.DEV ? import('./Canvas') : import(/* @vite-ignore */ url);
    void load().then((m) => setView(() => m.Canvas));
  }, []);
  // The same sheet in the same place, so nothing moves when the canvas arrives.
  return View ? <View /> : <div class="slot slot-canvas"><div class="canvas-fit is-waiting" /></div>;
}
