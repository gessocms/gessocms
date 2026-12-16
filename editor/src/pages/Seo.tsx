import { useEffect, useState } from 'preact/hooks';
import { Button, Select } from '../ui/controls';

import type { Node } from '../state/types';

function Inspect({ pages }: { pages: Page[] }) {
  const [id, choose] = useState('');
  const [result, show] = useState('');
  useEffect(() => {
    if (!id) return;
    const c = new AbortController();
    show('Checking…');
    fetch('/api/editor/pages/' + encodeURIComponent(id), { signal: c.signal })
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then(({ root }) => {
        if (c.signal.aborted) return;
        let headings = 0,
          images = 0;
        function visit(n: Node) {
          if (n.kind === 'heading' && n.props.level === 1 && n.props.text.trim()) headings++;
          if (n.kind === 'image' && !n.props.alt?.trim()) images++;
          n.children.forEach(visit);
        }
        visit(root);
        show(
          [
            headings === 1
              ? 'One main heading.'
              : headings
                ? 'Review multiple H1 headings.'
                : 'Add a descriptive H1 heading.',
            images
              ? images +
                (images === 1 ? ' image' : ' images') + ' without alt text. Describe meaningful images and leave decorative ones empty.'
              : 'No missing image descriptions.',
          ].join(' '),
        );
      })
      .catch(() => {
        if (!c.signal.aborted) show('Could not inspect this page.');
      });
    return () => c.abort();
  }, [id]);
  return (
    <article>
      <h3>Page content</h3>
      <p>Check headings and image descriptions in the current draft.</p>
      <Select aria-label="Inspect page" value={id} onChange={(e) => choose(e.currentTarget.value)}>
        <option value="">Choose a page</option>
        {pages.map((p) => (
          <option value={p.id}>
            {p.title} · /{p.slug}
          </option>
        ))}
      </Select>
      {id && <p role="status">{result}</p>}
    </article>
  );
}

type Page = { id: string; slug: string; title: string };
type Batch = { pages: Page[]; next_after: string | null };
type Issue = { page: Page; message: string };

export function Seo({ siteId }: { siteId: string }) {
  const [pages, setPages] = useState<Page[] | null>(null);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    let live = true;
    setPages(null);
    setError(false);
    void (async () => {
      try {
        let after: string | undefined;
        const all: Page[] = [];
        do {
          const q = after ? '?after=' + encodeURIComponent(after) : '';
          const r = await fetch(`/api/editor/sites/${encodeURIComponent(siteId)}/pages${q}`, {
            signal: controller.signal,
          });
          if (!r.ok) throw Error();
          const b: Batch = await r.json();
          all.push(...b.pages);
          after = b.next_after ?? undefined;
        } while (after);
        if (live) setPages(all);
      } catch {
        if (live && !controller.signal.aborted) setError(true);
      }
    })();
    return () => {
      live = false;
      controller.abort();
    };
  }, [siteId, retry]);
  const titles = new Map<string, number>();
  for (const p of pages || []) {
    const key = p.title.trim().toLocaleLowerCase();
    if (key) titles.set(key, (titles.get(key) || 0) + 1);
  }
  const issues: Issue[] = [];
  for (const p of pages || []) {
    const title = p.title.trim();
    if (!title) issues.push({ page: p, message: 'Add a descriptive page title in the editor.' });
    else if (title.length > 60)
      issues.push({ page: p, message: 'Shorten the title to about 60 characters.' });
    if ((titles.get(title.toLocaleLowerCase()) ?? 0) > 1)
      issues.push({ page: p, message: 'Make this title unique.' });
    if (p.slug.includes('_'))
      issues.push({ page: p, message: 'Use hyphens instead of underscores in the URL slug.' });
  }
  return (
    <section class="seo-page">
      <h1>SEO</h1>
      <p>Recommendations for your site’s pages, including drafts.</p>
      {error ? (
        <p role="alert">
          Couldn’t load page data. <Button onClick={() => setRetry(retry + 1)}>Retry</Button>
        </p>
      ) : pages === null ? (
        <p role="status">Loading pages…</p>
      ) : !pages.length ? (
        <p>No pages yet. Create a page to start reviewing SEO.</p>
      ) : (
        <>
          <p>
            {pages.length} {pages.length === 1 ? 'page' : 'pages'} · {issues.length} {issues.length === 1 ? 'recommendation' : 'recommendations'}
          </p>
          {!issues.length && <p>No title or URL issues found.</p>}
          <ul>
            {issues.map(({ page, message }, i) => (
              <li key={page.id + i}>
                <a href={'?page=' + encodeURIComponent(page.id)}>
                  {page.title || page.slug || 'Untitled page'}
                </a>
                : {message}
              </li>
            ))}
          </ul>
          <Inspect pages={pages} />
        </>
      )}
    </section>
  );
}
