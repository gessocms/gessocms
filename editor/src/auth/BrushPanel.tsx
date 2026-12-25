import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { Live } from './brush';
import { still } from './brushShape';

export { brushCode } from './brushShape';

/** How long the panel stays empty for the intro. Later than this the picture is there, and simply comes to life. */
const PATIENCE = 400;

interface Props {
  /** The live picture, while there is one, to tell it what happens in the form. */
  live?: { current: Live | null };
  /** Twelve bits of the site's name. Without them it is the brush of Gesso itself. */
  code?: number;
  /** Whether a field with a secret has the focus. */
  secret?: boolean;
  /** The form is not there yet, so neither is the shape. */
  wait?: boolean;
}

/**
 * The brush beside a form. It is decoration: the still picture is all there is
 * without `brush.js`, or for people who asked their device for less motion.
 */
export function BrushPanel({ live: outside, code, secret = false, wait = false }: Props) {
  const own = useRef<Live | null>(null);
  const live = outside ?? own;
  const canvas = useRef<HTMLCanvasElement>(null);
  const [shown, show] = useState<'' | 'still' | 'live'>('');
  const latest = useRef({ code, secret });
  latest.current = { code, secret };
  const begun = useRef(false);
  begun.current ||= !wait;

  useEffect(() => {
    if (!begun.current) return;
    const calm = matchMedia('(prefers-reduced-motion: reduce)'), dark = matchMedia('(prefers-color-scheme: dark)');
    let turn = 0, late = 0, empty = true;
    const picture = () => { empty = false; show('still'); };
    const halt = () => {
      turn++;
      clearTimeout(late);
      live.current?.stop();
      live.current = null;
    };
    const begin = async () => {
      halt();
      if (calm.matches) return picture();
      const mine = turn;
      if (empty) late = window.setTimeout(picture, PATIENCE);
      try {
        const url = './brush.js';
        const { start } = import.meta.env.DEV ? await import('./brush') : await import(/* @vite-ignore */ url) as typeof import('./brush');
        if (mine !== turn) return;
        clearTimeout(late);
        live.current = start(canvas.current!, { ...latest.current, intro: empty });
        empty = false;
        show('live');
      } catch {
        if (mine === turn) picture();
      }
    };
    void begin();
    calm.addEventListener('change', begin);
    // The live brush takes its ink from the page when it starts.
    dark.addEventListener('change', begin);
    return () => {
      calm.removeEventListener('change', begin);
      dark.removeEventListener('change', begin);
      halt();
    };
  }, [begun.current]);
  useEffect(() => live.current?.shape(code), [code]);
  useEffect(() => live.current?.secret(secret), [secret]);

  const drawing = useMemo(() => (shown === 'still' ? { __html: still(code) } : undefined), [shown, code]);
  return (
    <div class={'brush ' + shown} aria-hidden="true">
      {drawing && <div dangerouslySetInnerHTML={drawing} />}
      <canvas ref={canvas} />
    </div>
  );
}
