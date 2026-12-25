import type { ComponentType } from 'preact';
import { useScreen } from '../ui/loaded';

type Parts = typeof import('./Host');
const load = (): Promise<Parts> => {
  const url = './host.js';
  return import.meta.env.DEV ? import('./Host') : import(/* @vite-ignore */ url);
};

/** What few servers need, in a file of its own. The screen around it is complete without it. */
export function HostPart({ part, made }: { part: keyof Parts; made?: () => void }) {
  const { screen } = useScreen(load);
  const Part = screen?.[part] as ComponentType<{ made?: () => void }> | undefined;
  return Part ? <Part made={made} /> : null;
}
