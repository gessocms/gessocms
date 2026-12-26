import { useState } from 'preact/hooks';
import { newItemId } from '../collections/ids';
import { itemUrl } from '../collections/model';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { Problem, useLoaded } from '../ui/loaded';
import { follow, go } from '../ui/route';
import { Screen } from '../ui/Screen';
import { t } from '../words';
import { ChangeForm } from './ChangeForm';
import { viewUrl } from '../pages/views';
import { PagesTitle, type ViewProps } from './HeadOffice';
import { ALL, read, type Act, type Free, type Place, type Section } from './model';
import { KINDS } from './SectionForm';

interface Who { id: string; name: string }
interface Found {
  free: Free[];
  places: Place[];
  own: { location: Who; block: string; says: Record<string, string> }[];
  sections: { location: Who; section: Section }[];
  pages: { location: Who; title: string; slug: string }[];
}

/** What locations wrote themselves. Head office can use a section for everybody, or say the same everywhere again. */
export function Added(props: ViewProps) {
  const { siteId, all, reload, websites } = props;
  const got = useLoaded((signal) => read<Found>(siteId, '/added', signal), [siteId]);
  const [act, change] = useState<Act>();
  const may = can('publish');
  const found = got.value;
  if (!found) return <Screen>{got.error ? <Problem retry={got.reload}>{got.error}</Problem> : <Skeleton rows label={t('locations.Added.loading')} />}</Screen>;
  const blocks = [...new Set(found.own.map(({ block }) => block))];
  const here = new Set(found.places.map(({ id }) => id));
  return (
    <Screen about={t('locations.Added.about')}>
      <PagesTitle of={props} />
      {!blocks.length && !found.sections.length && !found.pages.length && <Empty title={t('locations.Added.none')}>{t('locations.Added.none_help')}</Empty>}
      {blocks.length > 0 && <h2 class="loc-title">{t('locations.Added.own')}</h2>}
      {blocks.map((block) => {
        const own = found.own.filter((one) => one.block === block);
        const free = found.free.find(({ id }) => id === block);
        return (
          <section class="loc-card" key={block}>
            <div class="loc-head">
              <strong>{free ? free.says.text ?? free.says.label ?? free.says.alt ?? t('locations.Parts.picture') : t('locations.Added.gone')}</strong>
              {may && free && <Button onClick={() => change({ does: 'same', blocks: [block] })}>{t('locations.Added.replace')}</Button>}
            </div>
            <p>{t('locations.Added.versions', { count: own.length })}</p>
            <ul class="loc-list">
              {own.slice(0, 20).map(({ location, says }) => (
                <li key={location.id}><a class="loc-name" href={itemUrl(location.id)} onClick={follow}>{location.name}</a> <q>{says.text ?? says.label ?? says.alt ?? ''}</q></li>
              ))}
            </ul>
            {own.length > 20 && <small>{t('locations.model.more', { count: own.length - 20 })}</small>}
          </section>
        );
      })}
      {found.sections.length > 0 && (
        <>
          <h2 class="loc-title">{t('locations.Added.sections')}</h2>
          <ul class="loc-list">
            {found.sections.slice(0, 200).map(({ location, section }) => (
              <li key={section.id}>
                <span class="loc-name">{section.title || section.label || section.text?.slice(0, 80) || KINDS[section.kind]} <small>{KINDS[section.kind]} · {location.name}{!here.has(section.at ?? '') && ' · ' + t('locations.Added.lost')}</small></span>
                <a class="g-button" href={itemUrl(location.id)} onClick={follow}>{t('locations.Changes.open')}</a>
                {may && found.places.length > 0 && <Button onClick={() => change({ does: 'section', section: { ...section, id: newItemId(), at: here.has(section.at ?? '') ? section.at : found.places[0].id } })}>{t('locations.Added.use')}</Button>}
              </li>
            ))}
          </ul>
        </>
      )}
      {found.pages.length > 0 && (
        <>
          <h2 class="loc-title">{t('locations.Added.pages')}</h2>
          <ul class="loc-list">
            {found.pages.slice(0, 200).map(({ location, title, slug }) => (
              <li key={location.id + slug}><a class="loc-name" href={itemUrl(location.id)} onClick={follow}>{title} <small>{location.name}</small></a></li>
            ))}
          </ul>
        </>
      )}
      {act && <ChangeForm siteId={siteId} all={all} act={act} where={ALL} close={() => change(undefined)} done={() => { change(undefined); reload(); go(viewUrl('changes')); }} />}
      {websites}
    </Screen>
  );
}
