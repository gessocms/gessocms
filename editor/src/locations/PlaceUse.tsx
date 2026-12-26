import { read } from './model';
import { useLoaded } from '../ui/loaded';
import { t } from '../words';

interface Added { sections: { location: { id: string }; section: { at?: string } }[] }

/** How many locations wrote something at a place of their layout. Asked for only while somebody looks at that place. */
export function PlaceUse({ site, id }: { site: string; id: string }) {
  const got = useLoaded((signal) => read<Added>(site, '/added', signal), [site]);
  if (!got.value) return null;
  const count = new Set(got.value.sections.filter(({ section }) => section.at === id).map(({ location }) => location.id)).size;
  return <p class="d-note">{count ? t('locations.PlaceUse.used', { count }) : t('locations.PlaceUse.empty')}</p>;
}
