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
  return View ? <View /> : null;
}
