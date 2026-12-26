import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { allCollections } from '../collections/collectionList';
import type { Value } from '../collections/model';
import { Skeleton } from '../ui/kit';
import { LoadError } from '../ui/loaded';
import { t } from '../words';

type PartsType = typeof import('./Parts').Parts;

/** What a location writes itself, when `item` is one. Every other field that looks like it stays as it is. */
export function LazyParts({ siteId, collection, children, ...props }: {
  siteId: string; collection: string; item: string; value: Value | undefined; onChange: (value: Value | undefined) => void; disabled: boolean; children: ComponentChildren;
}) {
  const [Parts, set] = useState<{ it?: PartsType }>();
  const [failed, fail] = useState(false);
  const load = () => {
    fail(false);
    const url = './locationParts.js';
    allCollections(siteId).then(async (all) => {
      if (all.find((c) => c.id === collection)?.chain !== 'locations') return set({});
      const mod = await (import.meta.env.DEV ? import('./Parts') : (import(/* @vite-ignore */ url) as Promise<typeof import('./Parts')>));
      set({ it: mod.Parts });
    }).catch(() => fail(true));
  };
  useEffect(load, [siteId, collection]);
  if (failed) return <LoadError retry={load}>{t('pages.frame.failed')}</LoadError>;
  if (!Parts) return <Skeleton label={t('locations.Parts.loading')} lines={4} />;
  return Parts.it ? <Parts.it siteId={siteId} {...props} /> : <>{children}</>;
}
