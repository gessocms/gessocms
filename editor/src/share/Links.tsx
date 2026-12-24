import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { readAllLinks, type PreviewLink } from './api';
import { Given } from './Given';
import { WORDS } from './words';

/** Every preview link of a site, for whoever answers for what is out. */
export function PreviewLinks({ siteId }: { siteId: string }) {
  const all = useLoaded((signal) => readAllLinks(siteId, signal), [siteId]);
  const { value } = all;
  return (
    <Screen about={WORDS.allIntro}>
      {all.error ? <LoadError retry={all.reload}>{WORDS.notLoaded}</LoadError> : !value && <Skeleton rows label={WORDS.loading} />}
      {value && <Given links={value.links} name={titled}
        gone={(id) => all.set({ ...value, links: value.links.filter((link) => link.id !== id) })} />}
    </Screen>
  );
}

function titled({ about, hidden }: PreviewLink) {
  if (!about) return WORDS.wholeSite;
  const title = about.title || WORDS.untitled;
  // Nothing opens from the trash.
  return hidden ? title : <a href={`?${about.type}=${encodeURIComponent(about.id)}`}>{title}</a>;
}
