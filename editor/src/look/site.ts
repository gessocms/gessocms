import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { inOwn } from './called';
import type { Names } from './names';

/** The names read last, so that choosing another block does not start without them. */
let last: { site: string; names: Names } | undefined;

/** The names and styles of a site. Read again each time a panel that shows them opens. */
export function useNames(siteId: string | undefined): Names | undefined {
  const [names, setNames] = useState(last?.site === siteId ? last?.names : undefined);
  useEffect(() => {
    if (!siteId) return;
    if (last?.site !== siteId) setNames(undefined);
    const c = new AbortController();
    request<Names>(`/sites/${encodeURIComponent(siteId)}/design`, { signal: c.signal }).then(
      (found) => {
        const { colors, type, space, radius, text, buttons } = found;
        const names = { ...found, colors: inOwn(colors), type: inOwn(type), space: inOwn(space), radius: inOwn(radius), text: inOwn(text), buttons: inOwn(buttons) };
        last = { site: siteId, names };
        setNames(names);
      },
      // Without them the fields still take values.
      () => {},
    );
    return () => c.abort();
  }, [siteId]);
  return names;
}
