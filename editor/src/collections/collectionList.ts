import { useEffect, useState } from 'preact/hooks';
import { listCollections, onCollections } from './api';
import type { Collection } from './model';

export let known: { site: string; list: Promise<Collection[]> } | undefined;
onCollections(() => {
  known = undefined;
});

/** The collections of a site, read once and again when one changes. */
export function allCollections(site: string): Promise<Collection[]> {
  if (known?.site !== site) {
    const list = listCollections(site);
    const entry = { site, list };
    known = entry;
    list.catch(() => {
      if (known === entry) known = undefined;
    });
  }
  return known.list;
}

export function useCollections(site: string): Collection[] | undefined {
  const [all, set] = useState<Collection[]>();
  useEffect(() => {
    let live = true;
    const read = () => void allCollections(site).then((list) => live && set(list), () => {});
    read();
    const stop = onCollections(read);
    return () => {
      live = false;
      stop();
    };
  }, [site]);
  return all;
}
