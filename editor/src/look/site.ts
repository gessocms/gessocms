import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import type { Names, Own } from './names';

/** The names read last, so that choosing another block does not start without them. */
let last: { site: string; names: Names } | undefined;

const addressOf = (siteId: string) => `/sites/${encodeURIComponent(siteId)}/design`;

/** The names and styles of a site. Read again each time a panel that shows them opens. */
export function useNames(siteId: string | undefined): Names | undefined {
  const [names, setNames] = useState(last?.site === siteId ? last?.names : undefined);
  useEffect(() => {
    if (!siteId) return;
    if (last?.site !== siteId) setNames(undefined);
    const c = new AbortController();
    request<Names>(addressOf(siteId), { signal: c.signal }).then(
      (found) => {
        last = { site: siteId, names: found };
        setNames(found);
      },
      // Without them the fields still take values.
      () => {},
    );
    const changed = () => last?.site === siteId && setNames(last.names);
    addEventListener('gesso:look', changed);
    return () => {
      c.abort();
      removeEventListener('gesso:look', changed);
    };
  }, [siteId]);
  return names;
}

/** Change what a site stores of its names and styles, from what is stored now. */
export async function changeNames(siteId: string, change: (names: Names) => Own): Promise<void> {
  const now = await request<Names>(addressOf(siteId));
  last = { site: siteId, names: await request<Names>(addressOf(siteId), { method: 'PUT', body: { revision: now.revision, own: change(now) } }) };
  dispatchEvent(new Event('gesso:look'));
}
