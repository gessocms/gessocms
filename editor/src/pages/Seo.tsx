import { useEffect, useRef, useState } from 'preact/hooks';
import { Button, Input, Select } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, startAgain } from '../ui/loaded';

import type { Node } from '../state/types';
import './seo.css';
import { t } from '../words';

/** `double`: another page has the same title. */
type Page = { id: string; slug: string; title: string; double: boolean };
/** `pages` is empty on a site with too many for a list, and `mend` has the first of `mend_count`. */
type Review = { count: number; pages: Page[]; mend: Page[]; mend_count: number; page: Page | null };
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

export function buildChecks(page: Page, { headings, missingAlt }: Content): Check[] {
  const title = page.title.trim();
  const duplicate = page.double;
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
        ? t('pages.Seo.no_alt_text_describe_meaningful', { missingAlt, value: missingAlt === 1 ? t('pages.Seo.image_has') : t('pages.Seo.images_have') })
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
  if (failed) return <LoadError retry={startAgain}>{t('pages.Seo.reload_the_editor_to_open')}</LoadError>;
  return Panel ? <Panel key={id} id={id} writer={writer} onSaved={onSaved} /> : <Skeleton label={t('pages.Seo.loading_metadata')} />;
}

export function Seo({ siteId, writer }: { siteId: string; writer: boolean }) {
  const [review, setReview] = useState<Review | null>(null);
  const [page, choose] = useState<Page | null>(null);
  const [many, setMany] = useState(false);
  const [query, setQuery] = useState('');
  const [found, find] = useState<{ q: string; pages: Page[] | null; more?: boolean }>();
  const search = useRef<HTMLInputElement>(null);
  const [content, setContent] = useState<Content>();
  const [listError, setListError] = useState(false);
  const [contentError, setContentError] = useState(false);
  const [revision, setRevision] = useState(0);
  const id = page?.id ?? '';
  const q = query.trim();
  const ask = async <T,>(more: Record<string, string>, signal: AbortSignal): Promise<T> => {
    const response = await fetch(`/api/editor/sites/${encodeURIComponent(siteId)}/seo?${new URLSearchParams({ review: 'true', ...more })}`, { signal });
    if (!response.ok) throw Error();
    return response.json();
  };

  useEffect(() => {
    const controller = new AbortController();
    setReview(null);
    setListError(false);
    ask<Review>({ page: id }, controller.signal).then(
      (next) => {
        setReview(next);
        setMany(next.count > next.pages.length);
        // Somebody may have picked another page meanwhile.
        choose((now) => ((now?.id ?? '') === id ? next.page : now));
      },
      () => {
        if (!controller.signal.aborted) setListError(true);
      },
    );
    return () => controller.abort();
  }, [siteId, revision]);

  useEffect(() => {
    if (!many || !q) return find(undefined);
    const controller = new AbortController();
    const timer = setTimeout(() => {
      ask<{ pages: Page[]; more: boolean }>({ q }, controller.signal).then(
        (answer) => find({ q, ...answer }),
        () => {
          if (!controller.signal.aborted) find({ q, pages: null });
        },
      );
    }, 150);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [siteId, many, q, revision]);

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
  const pick = (next: Page | null) => {
    setContent(undefined);
    setContentError(false);
    choose(next);
    setQuery('');
    if (many) search.current?.focus();
  };
  const checks = page && review && content ? buildChecks(page, content) : [];
  const named = (one: Page) => `${one.title || t('pages.Seo.untitled_page')} · /${one.slug}`;
  const passed = checks.filter((check) => check.passed).length;

  return (
    <section class="seo-page">
      <p>{t('pages.Seo.review_titles_urls_headings_and')}</p>
      {listError ? (
        <LoadError retry={recheck}>{t('pages.Seo.couldnt_load_page_data')}</LoadError>
      ) : !review && !id ? (
        <Skeleton label={t('pages.Seo.loading_pages')} />
      ) : review?.count === 0 ? (
        <p>{t('pages.Seo.no_pages_yet_create_a')}</p>
      ) : (
        <div class="seo-panel">
          <div class="seo-toolbar">
            <label>
              {t('pages.Seo.inspect_page')}
              {many ? (
                <Input ref={search} type="search" value={query} placeholder={t('pages.Seo.type_part_of_a_title')} onInput={(event) => setQuery(event.currentTarget.value)} />
              ) : (
                <Select value={id} disabled={!review} onChange={(event) => pick(review!.pages.find((entry) => entry.id === event.currentTarget.value) ?? null)}>
                  <option value="">{t('pages.Seo.choose_a_page')}</option>
                  {!review && <option value={id}>{t('pages.Seo.refreshing_page_list')}</option>}
                  {review?.pages.map((entry) => (
                    <option key={entry.id} value={entry.id}>
                      {named(entry)}
                    </option>
                  ))}
                </Select>
              )}
            </label>
            {id && (
              <Button onClick={recheck} disabled={!review || (!content && !contentError)}>
                {t('pages.Seo.recheck_page')}
              </Button>
            )}
          </div>
          {many && q && !found && <Skeleton label={t('pages.Seo.loading_pages')} />}
          {found && (
            <div class="seo-empty">
              {found.pages?.map((p) => (
                <Button key={p.id} onClick={() => pick(p)}>
                  {named(p)}
                </Button>
              ))}
              {!found.pages && <LoadError retry={recheck}>{t('pages.Seo.couldnt_load_page_data')}</LoadError>}
              {found.more && <p role="status">{t('pages.Seo.there_are_more_pages_keep')}</p>}
              {found.pages?.length === 0 && <p role="status">{t('richtext.LinkPicker.nothing_matches', { q: found.q })}</p>}
            </div>
          )}
          {many && page && <strong>{named(page)}</strong>}
          {id && <Settings id={id} writer={writer} onSaved={recheck} />}
          {!id ? (
            <div class="seo-empty">
              <p>{t('pages.Seo.choose_a_page_to_check')}</p>
              {review && review.mend_count > 0 ? (
                <>
                  <h3>{t('pages.Seo.titles_and_urls_to_review')}</h3>
                  {review.mend.map((p) => (
                    <Button key={p.id} onClick={() => pick(p)}>
                      {p.title || t('pages.Seo.untitled')} · /{p.slug}
                    </Button>
                  ))}
                  {review.mend_count > review.mend.length && <p>{t('pages.Seo.the_first_of', { shown: review.mend.length, count: review.mend_count })}</p>}
                </>
              ) : (
                <p>{t('pages.Seo.no_title_or_url_issues')}</p>
              )}
            </div>
          ) : contentError ? (
            <LoadError retry={recheck}>{t('pages.Seo.couldnt_inspect_this_page_recheck')}</LoadError>
          ) : !checks.length ? (
            <Skeleton label={t('pages.Seo.checking_page')} />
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
