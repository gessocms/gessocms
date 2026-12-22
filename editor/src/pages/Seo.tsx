import { useEffect, useState } from 'preact/hooks';
import { Button, Select } from '../ui/controls';

import type { Node } from '../state/types';
import './seo.css';

type Page = { id: string; slug: string; title: string };
type Batch = { pages: Page[]; next_after: string | null };
type Content = { headings: number; missingAlt: number };
type Check = { label: string; passed: boolean; detail: string };

function readContent(root: Node): Content {
  const content = { headings: 0, missingAlt: 0 };
  function visit(node: Node) {
    if (node.kind === 'heading' && node.props.level === 1 && node.props.text.trim()) {
      content.headings++;
    }
    if (node.kind === 'image' && !node.props.alt?.trim()) content.missingAlt++;
    node.children.forEach(visit);
  }
  visit(root);
  return content;
}

export function buildChecks(page: Page, pages: Page[], { headings, missingAlt }: Content): Check[] {
  const title = page.title.trim();
  const duplicate = pages.some(
    (other) => other.id !== page.id && other.title.trim().toLocaleLowerCase() === title.toLocaleLowerCase(),
  );
  return [
    {
      label: 'Page title',
      passed: Boolean(title) && title.length <= 60,
      detail: !title
        ? 'Add a descriptive title.'
        : title.length > 60
          ? 'Shorten the title to about 60 characters.'
          : 'The title is 60 characters or fewer.',
    },
    {
      label: 'Unique title',
      passed: Boolean(title) && !duplicate,
      detail: !title
        ? 'Add a title that distinguishes this page from other pages.'
        : duplicate
          ? 'Another page uses this title. Give this page a distinct title.'
          : 'No other page uses this title.',
    },
    {
      label: 'URL slug',
      passed: !page.slug.includes('_') && page.slug.length <= 75,
      detail: page.slug.includes('_')
        ? 'Replace underscores with hyphens.'
        : page.slug.length > 75
          ? 'Consider a shorter, more descriptive URL.'
          : 'The URL is concise and contains no underscores.',
    },
    {
      label: 'Main heading',
      passed: headings === 1,
      detail:
        headings === 1
          ? 'The page has one main heading.'
          : headings
            ? 'Keep one main heading and change the others to subheadings.'
            : 'Add a descriptive H1 heading to the page.',
    },
    {
      label: 'Image descriptions',
      passed: missingAlt === 0,
      detail: missingAlt
        ? `${missingAlt} ${missingAlt === 1 ? 'image has' : 'images have'} no alt text. Describe meaningful images and leave decorative images empty.`
        : 'No missing image descriptions.',
    },
  ];
}

function Settings({ id, writer, onSaved }: { id: string; writer: boolean; onSaved: () => void }) {
  const [Panel, mount] = useState<typeof import('./Metadata').Metadata>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    // Not `new URL(…, import.meta.url)`; see Analytics.tsx.
    const url = './metadata.js';
    const module = import.meta.env.DEV ? import('./Metadata') : import(/* @vite-ignore */ url);
    module.then((m) => mount(() => m.Metadata)).catch(() => fail(true));
  }, []);
  if (failed) return <p role="alert">Reload the editor to open metadata settings.</p>;
  return Panel ? <Panel key={id} id={id} writer={writer} onSaved={onSaved} /> : <p>Loading metadata…</p>;
}

export function Seo({ siteId, writer }: { siteId: string; writer: boolean }) {
  const [pages, setPages] = useState<Page[] | null>(null);
  const [id, choose] = useState('');
  const [content, setContent] = useState<Content>();
  const [listError, setListError] = useState(false);
  const [contentError, setContentError] = useState(false);
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    setPages(null);
    setListError(false);
    void (async () => {
      try {
        let after: string | undefined;
        const all: Page[] = [];
        do {
          const query = after ? '?after=' + encodeURIComponent(after) : '';
          const response = await fetch(`/api/editor/sites/${encodeURIComponent(siteId)}/seo${query}`, {
            signal: controller.signal,
          });
          if (!response.ok) throw Error();
          const batch: Batch = await response.json();
          all.push(...batch.pages);
          after = batch.next_after ?? undefined;
        } while (after);
        if (!controller.signal.aborted) {
          setPages(all);
          choose((current) => (all.some((page) => page.id === current) ? current : ''));
        }
      } catch {
        if (!controller.signal.aborted) setListError(true);
      }
    })();
    return () => controller.abort();
  }, [siteId, revision]);

  useEffect(() => {
    setContent(undefined);
    setContentError(false);
    if (!id) return;
    const controller = new AbortController();
    fetch('/api/editor/pages/' + encodeURIComponent(id), { signal: controller.signal })
      .then((response) => {
        if (!response.ok) throw Error();
        return response.json() as Promise<{ root: Node }>;
      })
      .then(({ root }) => {
        if (!controller.signal.aborted) setContent(readContent(root));
      })
      .catch(() => {
        if (!controller.signal.aborted) setContentError(true);
      });
    return () => controller.abort();
  }, [siteId, id, revision]);

  const recheck = () => {
    setContent(undefined);
    setContentError(false);
    setRevision((current) => current + 1);
  };
  const page = pages?.find((entry) => entry.id === id);
  const checks = page && pages && content ? buildChecks(page, pages, content) : [];
  const counts = new Map<string, number>();
  for (const p of pages ?? []) {
    const key = p.title.trim().toLowerCase();
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const flagged = pages?.filter(
    (p) =>
      !p.title.trim() ||
      p.title.trim().length > 60 ||
      (counts.get(p.title.trim().toLowerCase()) ?? 0) > 1 ||
      p.slug.length > 75 ||
      p.slug.includes('_'),
  );
  const passed = checks.filter((check) => check.passed).length;

  return (
    <section class="seo-page">
      <header class="seo-heading">
        <h1>SEO</h1>
        <p>Review titles, URLs, headings and image descriptions in your page drafts.</p>
      </header>
      {listError ? (
        <p role="alert">
          Couldn’t load page data. <Button onClick={recheck}>Retry</Button>
        </p>
      ) : pages === null && !id ? (
        <p role="status">Loading pages…</p>
      ) : pages?.length === 0 ? (
        <p>No pages yet. Create a page to start reviewing SEO.</p>
      ) : (
        <div class="seo-panel">
          <div class="seo-toolbar">
            <label>
              Inspect page
              <Select
                value={id}
                disabled={!pages}
                onChange={(event) => {
                  setContent(undefined);
                  setContentError(false);
                  choose(event.currentTarget.value);
                }}
              >
                <option value="">Choose a page</option>
                {!pages && <option value={id}>Refreshing page list…</option>}
                {pages?.map((entry) => (
                  <option key={entry.id} value={entry.id}>
                    {entry.title || 'Untitled page'} · /{entry.slug}
                  </option>
                ))}
              </Select>
            </label>
            {id && (
              <Button onClick={recheck} disabled={!pages || (!content && !contentError)}>
                Recheck page
              </Button>
            )}
          </div>
          {id && <Settings id={id} writer={writer} onSaved={recheck} />}
          {!id ? (
            <div class="seo-empty">
              <p>Choose a page to check its headings and images.</p>
              {flagged && flagged.length > 0 ? (
                <>
                  <h3>Titles and URLs to review</h3>
                  {flagged.map((p) => (
                    <Button key={p.id} onClick={() => choose(p.id)}>
                      {p.title || 'Untitled'} · /{p.slug}
                    </Button>
                  ))}
                </>
              ) : (
                <p>No title or URL issues found.</p>
              )}
            </div>
          ) : contentError ? (
            <p role="alert">Couldn’t inspect this page. Recheck to try again.</p>
          ) : !checks.length ? (
            <p role="status">Checking page…</p>
          ) : (
            <div class="seo-results">
              <div class="seo-progress">
                <div>
                  <h2>Improvement checklist</h2>
                  <p role="status">
                    {passed} of {checks.length} checks passed
                  </p>
                </div>
                <progress aria-label="SEO checks passed" value={passed} max={checks.length} />
              </div>
              <ul class="seo-checks">
                {checks.map((check) => (
                  <li key={check.label}>
                    <span class={check.passed ? 'seo-marker is-passed' : 'seo-marker'} aria-hidden="true">
                      {check.passed ? '✓' : '!'}
                    </span>
                    <div>
                      <strong>{check.label}</strong>
                      <p>{check.detail}</p>
                    </div>
                    <span class="seo-check-status">{check.passed ? 'Passed' : 'Needs attention'}</span>
                  </li>
                ))}
              </ul>
              <a class="g-button g-button--secondary seo-edit" href={'?page=' + encodeURIComponent(id)}>
                Edit page
              </a>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
