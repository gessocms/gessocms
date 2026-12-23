import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';

interface Found {
  id: string;
  title: string;
  path: string | null;
  state: 'draft' | 'published' | 'changed';
}

let site: Promise<string | undefined> | undefined;
const siteId = () => {
  site ??= request<{ sites: { id: string }[] }>('/sites').then(({ sites }) => sites[0]?.id);
  site.catch(() => (site = undefined));
  return site;
};

/** Posts, products and other items with a page of their own, to link to. */
export function ItemLinks({ query, onPick }: { query: string; onPick: (link: { href: string; label: string }) => void }) {
  const [items, setItems] = useState<Found[]>([]);
  const [failed, fail] = useState(false);
  useEffect(() => {
    const abort = new AbortController();
    const timer = setTimeout(() => {
      siteId()
        .then((id) => (id ? request<{ items: Found[] }>(`/sites/${encodeURIComponent(id)}/find?${new URLSearchParams({ q: query, limit: '20' })}`, { signal: abort.signal }) : { items: [] }))
        .then(({ items: found }) => {
          setItems(found.filter((item) => item.path));
          fail(false);
        })
        .catch(() => !abort.signal.aborted && fail(true));
    }, query ? 150 : 0);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [query]);
  if (failed) return <p role="alert">The items of your collections could not be searched.</p>;
  if (!items.length) return null;
  return (
    <>
      <p id="link-items">Items</p>
      <ul aria-labelledby="link-items">
        {items.map(({ id, title, path, state }) => (
          <li key={id}>
            <button type="button" onClick={() => onPick({ href: path!, label: title || path! })}>
              <span>{title || 'Untitled'}{state === 'draft' && ' (draft)'}</span>
              <small>{path}</small>
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}
