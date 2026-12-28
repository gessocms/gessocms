import type { ComponentType } from 'preact';
import { useScreen } from '../ui/loaded';

/** A version that is newer than the one that runs. */
export interface News { newer: string; security: boolean }

type Parts = typeof import('./Host');
const load = (): Promise<Parts> => {
  const url = './host.js';
  return import.meta.env.DEV ? import('./Host') : import(/* @vite-ignore */ url);
};

/** What few servers need, in a file of its own. The screen around it is complete without it. */
export function HostPart({ part, ...given }: { part: keyof Parts; made?: () => void; news?: News }) {
  const { screen } = useScreen(load);
  const Part = screen?.[part] as ComponentType<typeof given> | undefined;
  return Part ? <Part {...given} /> : null;
}
