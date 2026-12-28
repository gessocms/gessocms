import { useEffect, useRef } from 'preact/hooks';
import { heardLast } from '../api/stream';

/** Calls `moved` when the review or the plan of this draft moves on, whoever does it. Nothing is asked for meanwhile. */
export function useRound(id: string, moved: () => void): void {
  const run = useRef(moved);
  run.current = moved;
  useEffect(() => {
    const before = heardLast();
    let known = before?.id === id ? before.round : undefined;
    const hear = (event: Event) => {
      const now = (event as CustomEvent<{ id: string; round?: unknown }>).detail;
      if (now.id !== id) return;
      if (known !== undefined && known !== now.round) run.current();
      known = now.round;
    };
    addEventListener('gesso:draft', hear);
    return () => removeEventListener('gesso:draft', hear);
  }, [id]);
}
