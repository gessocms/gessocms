import { useEffect, useState } from 'preact/hooks';
import type { Names } from '../../look/names';
import type { Hard } from '../../pages/readable';
import type { Node } from '../../state';

type Readable = typeof import('../../pages/readable');
let readable: Readable | undefined;

/** Whether the words of a block are hard to read against what is behind them. */
export function useHard(root: Node | undefined, id: string | undefined, names: Names | undefined, dark = false): Hard | undefined {
  const [, arrived] = useState(readable);
  useEffect(() => {
    if (readable) return;
    const url = './readable.js';
    const load: Promise<Readable> = import.meta.env.DEV ? import('../../pages/readable') : import(/* @vite-ignore */ url);
    load.then((m) => arrived((readable = m)), () => {});
  }, []);
  if (!readable || !root || !id || !names) return;
  const value = (name: string) => names.colors.find((one) => one.id === name)?.value ?? '';
  const theme = { ink: value('ink'), paper: value('paper'), accent: value('accent') };
  return (dark ? readable.hardInTheDark(root, names) : readable.hardParts(root, theme, names)).find((part) => part.id === id);
}
