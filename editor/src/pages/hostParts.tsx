import type { ComponentType } from 'preact';
import { useScreen } from '../ui/loaded';
import type { Nightly } from './backupsApi';

/** A version that is newer than the one that runs. */
export interface News { newer: string; security: boolean }

type Parts = typeof import('./Host');
const load = (): Promise<Parts> => {
  const url = './host.js';
  return import.meta.env.DEV ? import('./Host') : import(/* @vite-ignore */ url);
};

/** New work is in no backup. `problem` says why, where Gesso tried. */
export interface NoBackup { problem: 'space' | 'failed' | null; lastAt: number | null }

/** What few servers need, in a file of its own. The screen around it is complete without it. */
export function HostPart({ part, ...given }: { part: keyof Parts; made?: () => void; news?: News; backup?: NoBackup; nightly?: Nightly }) {
  const { screen } = useScreen(load);
  const Part = screen?.[part] as ComponentType<typeof given> | undefined;
  return Part ? <Part {...given} /> : null;
}
