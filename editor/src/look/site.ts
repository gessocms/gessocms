import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { inOwn } from './called';
import { FAMILIES, GROUPS, type Named, type Names, type Own } from './names';

/** The names read last, so that choosing another block does not start without them. */
let last: { site: string; names: Names } | undefined;

/** Two parts of the screen may ask at the same time. */
let reading: { site: string; names: Promise<Names> } | undefined;

/** What every site has goes by its name in the language of the editor. */
const inWords = (names: Names): Names => ({ ...names, ...Object.fromEntries([...GROUPS, ...FAMILIES].map((kind) => [kind, inOwn(names[kind] as Named[])])) });

const addressOf = (siteId: string) => `/sites/${encodeURIComponent(siteId)}/design`;

function read(site: string): Promise<Names> {
  if (reading?.site !== site) {
    const names = request<Names>(addressOf(site)).then(inWords);
    const mine = (reading = { site, names });
    const done = () => { if (reading === mine) reading = undefined; };
    names.then(done, done);
  }
  return reading.names;
}

/** The names and styles of a site. Read again each time a panel that shows them opens. */
export function useNames(siteId: string | undefined): Names | undefined {
  const [names, setNames] = useState(last?.site === siteId ? last?.names : undefined);
  useEffect(() => {
    if (!siteId) return;
    if (last?.site !== siteId) setNames(undefined);
    let here = true;
    read(siteId).then(
      (found) => {
        if (!here) return;
        last = { site: siteId, names: found };
        setNames(found);
      },
      // Without them the fields still take values.
      () => {},
    );
    const changed = () => last?.site === siteId && setNames(last.names);
    addEventListener('gesso:look', changed);
    return () => {
      here = false;
      removeEventListener('gesso:look', changed);
    };
  }, [siteId]);
  return names;
}

/** Change what a site stores of its names and styles, from what is stored now. */
export async function changeNames(siteId: string, change: (names: Names) => Own): Promise<void> {
  const now = await request<Names>(addressOf(siteId));
  last = { site: siteId, names: inWords(await request<Names>(addressOf(siteId), { method: 'PUT', body: { revision: now.revision, own: change(now) } })) };
  dispatchEvent(new Event('gesso:look'));
}
