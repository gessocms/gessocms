import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { t } from '../words';

interface Added { sections: { location: { id: string }; section: { at?: string } }[] }

/** How many locations wrote something at a place of their layout. Asked for only while somebody looks at that place. */
export function PlaceUse({ site, id }: { site: string; id: string }) {
  const [added, know] = useState<Added>();
  useEffect(() => {
    const stop = new AbortController();
    // Without it nothing is missing but this one line.
    request<Added>(`/sites/${encodeURIComponent(site)}/locations/added`, { signal: stop.signal }).then(know, () => {});
    return () => stop.abort();
  }, [site]);
  if (!added) return null;
  const count = new Set(added.sections.filter(({ section }) => section.at === id).map(({ location }) => location.id)).size;
  return <p class="d-note">{count ? t('locations.PlaceUse.used', { count }) : t('locations.PlaceUse.empty')}</p>;
}
