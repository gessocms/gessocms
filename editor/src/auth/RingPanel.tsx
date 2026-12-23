import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { Live } from './ring';
import { still } from './ringShape';

export { ringCode } from './ringShape';

/** How long the panel stays empty for the intro. Later than this the picture is there, and simply comes to life. */
const PATIENCE = 400;

interface Props {
  /** The live picture, while there is one, to tell it what happens in the form. */
  live?: { current: Live | null };
  /** Twelve bits of the site's name. Without them it is the ring of Gesso itself. */
  code?: number;
  /** Whether a field with a secret has the focus. */
  secret?: boolean;
  /** The form is not there yet, so neither is the shape. */
  wait?: boolean;
}

/**
 * The ring beside a form. It is decoration: the still picture is all there is
 * without `ring.js`, or for people who asked their device for less motion.
 */
export function RingPanel({ live: outside, code, secret = false, wait = false }: Props) {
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
    const calm = matchMedia('(prefers-reduced-motion: reduce)');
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
        const url = './ring.js';
        const { start } = import.meta.env.DEV ? await import('./ring') : await import(/* @vite-ignore */ url) as typeof import('./ring');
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
    return () => {
      calm.removeEventListener('change', begin);
      halt();
    };
  }, [begun.current]);
  useEffect(() => live.current?.shape(code), [code]);
  useEffect(() => live.current?.secret(secret), [secret]);

  const drawing = useMemo(() => (shown === 'still' ? { __html: still(code) } : undefined), [shown, code]);
  return (
    <div class={'ring ' + shown} aria-hidden="true">
      {drawing && <div dangerouslySetInnerHTML={drawing} />}
      <canvas ref={canvas} />
    </div>
  );
}
