import { useEffect, useState } from 'preact/hooks';
import { Button, Select } from '../ui/controls';

import type { Node } from '../state/types';
import './seo.css';
import { t } from '../words';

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
      label: t('pages.Seo.page_title'),
      passed: Boolean(title) && title.length <= 60,
      detail: !title
        ? t('pages.Seo.add_a_descriptive_title')
        : title.length > 60
          ? t('pages.Seo.shorten_the_title_to_about')
          : t('pages.Seo.the_title_is_60_characters'),
    },
    {
      label: t('pages.Seo.unique_title'),
      passed: Boolean(title) && !duplicate,
      detail: !title
        ? t('pages.Seo.add_a_title_that_distinguishes')
        : duplicate
          ? t('pages.Seo.another_page_uses_this_title')
          : t('pages.Seo.no_other_page_uses_this'),
    },
    {
      label: t('pages.Seo.url_slug'),
      passed: !page.slug.includes('_') && page.slug.length <= 75,
      detail: page.slug.includes('_')
        ? t('pages.Seo.replace_underscores_with_hyphens')
        : page.slug.length > 75
          ? t('pages.Seo.consider_a_shorter_more_descriptive')
          : t('pages.Seo.the_url_is_concise_and'),
    },
    {
      label: t('pages.Seo.main_heading'),
      passed: headings === 1,
      detail:
        headings === 1
          ? t('pages.Seo.the_page_has_one_main')
          : headings
            ? t('pages.Seo.keep_one_main_heading_and')
            : t('pages.Seo.add_a_descriptive_h1_heading'),
    },
    {
      label: t('pages.Seo.image_descriptions'),
      passed: missingAlt === 0,
      detail: missingAlt
        ? `${missingAlt} ${missingAlt === 1 ? t('pages.Seo.image_has') : t('pages.Seo.images_have')} no alt text. Describe meaningful images and leave decorative images empty.`
        : t('pages.Seo.no_missing_image_descriptions'),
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
  if (failed) return <p role="alert">{t('pages.Seo.reload_the_editor_to_open')}</p>;
  return Panel ? <Panel key={id} id={id} writer={writer} onSaved={onSaved} /> : <p>{t('pages.Seo.loading_metadata')}</p>;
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
        <h1>{t('pages.Seo.seo')}</h1>
        <p>{t('pages.Seo.review_titles_urls_headings_and')}</p>
      </header>
      {listError ? (
        <p role="alert">
          {t('pages.Seo.couldnt_load_page_data')} <Button onClick={recheck}>{t('pages.Seo.retry')}</Button>
        </p>
      ) : pages === null && !id ? (
        <p role="status">{t('pages.Seo.loading_pages')}</p>
      ) : pages?.length === 0 ? (
        <p>{t('pages.Seo.no_pages_yet_create_a')}</p>
      ) : (
        <div class="seo-panel">
          <div class="seo-toolbar">
            <label>
              {t('pages.Seo.inspect_page')}
              <Select
                value={id}
                disabled={!pages}
                onChange={(event) => {
                  setContent(undefined);
                  setContentError(false);
                  choose(event.currentTarget.value);
                }}
              >
                <option value="">{t('pages.Seo.choose_a_page')}</option>
                {!pages && <option value={id}>{t('pages.Seo.refreshing_page_list')}</option>}
                {pages?.map((entry) => (
                  <option key={entry.id} value={entry.id}>
                    {entry.title || t('pages.Seo.untitled_page')} · /{entry.slug}
                  </option>
                ))}
              </Select>
            </label>
            {id && (
              <Button onClick={recheck} disabled={!pages || (!content && !contentError)}>
                {t('pages.Seo.recheck_page')}
              </Button>
            )}
          </div>
          {id && <Settings id={id} writer={writer} onSaved={recheck} />}
          {!id ? (
            <div class="seo-empty">
              <p>{t('pages.Seo.choose_a_page_to_check')}</p>
              {flagged && flagged.length > 0 ? (
                <>
                  <h3>{t('pages.Seo.titles_and_urls_to_review')}</h3>
                  {flagged.map((p) => (
                    <Button key={p.id} onClick={() => choose(p.id)}>
                      {p.title || t('pages.Seo.untitled')} · /{p.slug}
                    </Button>
                  ))}
                </>
              ) : (
                <p>{t('pages.Seo.no_title_or_url_issues')}</p>
              )}
            </div>
          ) : contentError ? (
            <p role="alert">{t('pages.Seo.couldnt_inspect_this_page_recheck')}</p>
          ) : !checks.length ? (
            <p role="status">{t('pages.Seo.checking_page')}</p>
          ) : (
            <div class="seo-results">
              <div class="seo-progress">
                <div>
                  <h2>{t('pages.Seo.improvement_checklist')}</h2>
                  <p role="status">
                    {t('pages.Seo.of_checks_passed', { passed, count: checks.length })}
                  </p>
                </div>
                <progress aria-label={t('pages.Seo.seo_checks_passed')} value={passed} max={checks.length} />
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
                    <span class="seo-check-status">{check.passed ? t('pages.Seo.passed') : t('pages.Seo.needs_attention')}</span>
                  </li>
                ))}
              </ul>
              <a class="g-button g-button--secondary seo-edit" href={'?page=' + encodeURIComponent(id)}>
                {t('pages.Seo.edit_page')}
              </a>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
