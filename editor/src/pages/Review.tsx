import { Approval, isReady, type ApprovalState } from './Approval';
import { AlsoDrafts } from '../collections/AlsoDrafts';
import { chosenAtFirst, rememberLeft, worstOf, type NamedDraft } from '../collections/checks';
import { Schedule } from './Schedule';
import { useEffect, useState } from 'preact/hooks';
import type { Page, Node } from '../state/types';
import { embedOf } from '../canvas/embed';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { useUnsavedInside } from '../ui/unsaved';
import { AddressPrompt } from './Address';
import { tabLabel } from './settingsTabs';
import { leftovers, loadLists, openFirst, type Lists } from './leftovers';
import { HOSTS } from './liveApi';
import type { Metadata, Snapshot } from './Metadata';
import { t } from '../words';

type LinkTargets = {
  /** Absent for a template. */
  current: string | null;
  published: string[];
  drafts: string[];
  redirects: string[];
  /** Old addresses that a host cannot forward. */
  unsupported?: { host: string; sources: string[] }[];
  /** Images whose file was deleted from the media library. */
  missingImages?: number;
};
/** What the server found on the finished page, its lists and header included. */
export type Finding = { code: string; level: string; title: string; message: string; links?: string[] };
/** A page of this site, as opposed to a file or something the server answers. */
const PAGE_PATH = /^\/(?!(?:media|api|forms|editor)\/)([a-z0-9-]+(?:\/[a-z0-9-]+)*)\/?$/;

export function inspectPage(
  root: Node,
  { title, metadata }: Snapshot,
  targets?: LinkTargets | null,
  found: Finding[] = [],
  /** An item template: every item brings its own title, summary and address. */
  template = false,
  /** Drafts that can go out in the same step, which says more than a warning. */
  offered: NamedDraft[] = [],
) {
  const live = new Set<string | null>(targets && [targets.current, ...targets.published, ...targets.redirects]);
  const drafts = new Set(targets?.drafts);
  const missingPages = new Set<string>();
  const draftPages = new Set<string>();
  let headings = 0,
    missing = 0,
    alt = 0,
    links = 0,
    embeds = 0,
    refused = 0;
  function visit(n: Node) {
    if (n.kind === 'heading' && n.props.level === 1 && (n.binding?.field || n.props.text.trim())) headings++;
    if (n.kind === 'image') {
      // An image from a collection gets its source and description from each item.
      if (n.binding?.field || n.binding?.props?.src) {
        // Nothing to say about it here.
      } else if (!n.props.src?.trim()) missing++;
      else if (!n.binding?.props?.alt && !n.props.alt?.trim()) alt++;
    }
    if (n.kind === 'embed') {
      if (!n.props.href?.trim()) embeds++;
      else if (!embedOf(n.props.href)) refused++;
    }
    if ((n.kind === 'link' || n.kind === 'button') && !n.binding?.props?.href && !n.binding?.href) {
      const href = n.props.href?.trim();
      if (!href || href === '#') links++;
      else if (targets) {
        const path = href.split(/[?#]/, 1)[0];
        const slug = path === '/' ? '' : PAGE_PATH.exec(path)?.[1];
        if (slug !== undefined && !live.has(slug)) {
          (drafts.has(slug) ? draftPages : missingPages).add('/' + slug);
        }
      }
    }
    n.children.forEach(visit);
  }
  visit(root);
  for (const { code, links = [] } of found) {
    const paths = links.map((link) => (link === '/' ? link : link.replace(/\/$/, '')));
    if (code === 'link_missing') paths.forEach((path) => missingPages.add(path));
    if (code === 'link_draft') paths.forEach((path) => draftPages.add(path));
  }
  for (const { path } of offered) if (path) draftPages.delete(path === '/' ? path : path.replace(/\/$/, ''));
  const name = metadata.title.trim() || title.trim();
  return [
    ...(template ? [] : [
      [t('pages.Review.search_title'), !name ? t('pages.Review.add_a_title') : name.length > 60 ? t('pages.Review.consider_a_shorter_title') : ''],
      [t('pages.Review.meta_description'), metadata.description.trim() ? '' : t('pages.Review.add_a_search_summary')],
      [t('pages.Review.search_visibility'), metadata.noindex ? t('pages.Review.this_page_asks_search_engines') : ''],
    ]),
    [
      t('pages.Review.main_heading'),
      headings === 1 ? '' : headings ? t('pages.Review.review_multiple_h1_headings') : t('pages.Review.add_one_descriptive_h1'),
    ],
    [
      t('pages.Review.images'),
      missing
        ? missingSources(missing)
        : alt
          ? t('pages.Review.review_missing_alt_text_on', { alt, value: alt === 1 ? t('pages.Review.image') : t('pages.Review.images_2') })
          : '',
    ],
    [
      t('pages.Review.links_and_buttons'),
      [
        targets === null ? t('pages.Review.could_not_verify_internal_link') : '',
        links ? t('pages.Review.missing_or_set_to', { links, value: links === 1 ? t('pages.Review.destination_is') : t('pages.Review.destinations_are') }) : '',
        missingPages.size ? t('pages.Review.fix_links_to_missing_pages', { value: [...missingPages].join(', ') }) : '',
        draftPages.size
          ? t('pages.Review.publish_these_draft_destinations_or', { value: [...draftPages].join(', ') })
          : '',
      ]
        .filter(Boolean)
        .join(' '),
    ],
    ...only(t('pages.Review.deleted_files'), [
      targets?.missingImages &&
        t('pages.Review.deleted_from_the_media_library', { missingImages: targets.missingImages, value: targets.missingImages === 1 ? t('pages.Review.file_was') : t('pages.Review.files_were') }),
    ]),
    ...only(t('pages.Review.embeds'), [
      embeds && t('pages.Review.no_link_yet_and_will', { embeds, value: embeds === 1 ? t('pages.Review.embed_has') : t('pages.Review.embeds_have') }),
      refused &&
        t('pages.Review.that_cannot_be_shown_and', { refused, value: refused === 1 ? t('pages.Review.embed_has_a_link') : t('pages.Review.embeds_have_links') }),
    ]),
    ...found.filter(({ code }) => !code.startsWith('link_') && !(code === 'list_drafts' && offered.length))
      .map(({ code, title, message }) => [title, message, ...(code === 'site_links' ? ['Navigation'] : [])]),
    ...(targets?.unsupported ?? []).map(({ host, sources }) => [
      t('pages.Review.old_addresses'),
      t('pages.Review.not_forwarded_on_links_to', { HOSTS: HOSTS[host] ?? host, sources: sources.slice(0, 5).join(', '), value: sources.length > 5 ? t('pages.Review.and_more', { value: sources.length - 5 }) : '' }),
    ]),
  ];
}

/** Texts that are lost on the color behind them, in the theme of the site. */
async function checkColors(page: Page, signal: AbortSignal): Promise<string> {
  const url = './readable.js';
  try {
    const { readingNoteOf }: typeof import('./readable') =
      import.meta.env.DEV ? await import('./readable') : await import(/* @vite-ignore */ url);
    const r = await fetch('/api/editor/sites/' + encodeURIComponent(page.siteId ?? '') + '/appearance', { signal });
    return r.ok ? readingNoteOf(page.root, (await r.json()).theme) : '';
  } catch {
    return '';
  }
}

/** A check that is listed only when it found something. */
function only(label: string, found: (string | 0 | undefined)[]): string[][] {
  const text = found.filter(Boolean).join(' ');
  return text ? [[label, text]] : [];
}

function missingSources(count: number) {
  return t('pages.Review.a_source', { count, value: count === 1 ? t('pages.Review.image_needs') : t('pages.Review.images_need') });
}

/** What the button does to the site. */
export function effect(template: boolean, also: number): string {
  const own = template ? t('pages.Review.publishing_changes_the_page_of') : t('pages.Review.publishing_replaces_what_visitors_see');
  if (also) return t('pages.Review.this_also_puts_online', { own, also, value: also === 1 ? t('pages.Review.draft') : t('pages.Review.drafts') });
  return template ? own : own + t('pages.Review.other_pages_stay_as_they');
}

type Props = {
  page: Page;
  review: boolean;
  close: () => void;
  /** `headers` come with an owner's decision to skip the approval, `also` are drafts that go out in the same step. */
  publish: (headers: Record<string, string> | undefined, also: string[]) => void;
  saved: () => void;
};

export function Review({ page, review, close, publish, saved }: Props) {
  const writer = can('edit');
  const [settings, showSettings] = useState(!review);
  const [Panel, mount] = useState<typeof Metadata>();
  const [error, fail] = useState('');
  const [data, setData] = useState<Snapshot>();
  const [approval, setApproval] = useState<ApprovalState>();
  const [decided, decide] = useState(false);
  const [targets, setTargets] = useState<LinkTargets | null>();
  const [lists, setLists] = useState<Lists | null>();
  const [reading, setReading] = useState('');
  const [found, setFound] = useState<Finding[] | null>();
  const [drafts, offer] = useState<NamedDraft[]>([]);
  const [also, choose] = useState<ReadonlySet<string>>(new Set());
  const [retry, refresh] = useState(0);
  const [saving, wait] = useState(false);
  const { mayClose } = useUnsavedInside();
  const [Compare, setCompare] = useState<typeof import('./Changes').Changes>();
  useEffect(() => {
    if (settings || Compare) return;
    const url = './changes.js';
    // The checklist works without the comparison, which says so itself when it is late.
    void (import.meta.env.DEV ? import('./Changes') : import(/* @vite-ignore */ url)).then(
      (m) => setCompare(() => m.Changes),
      () => {},
    );
  }, [settings, Compare]);
  useEffect(() => {
    const c = new AbortController();
    document.querySelector('.page-review')?.scrollTo(0, 0);
    fail('');
    setData(undefined);
    setTargets(undefined);
    async function load() {
      if (settings) {
        const url = './metadata.js';
        const m = import.meta.env.DEV ? await import('./Metadata') : await import(/* @vite-ignore */ url);
        if (!c.signal.aborted) mount(() => m.Metadata);
        return;
      }
      const h = globalThis.__gesso!;
      await h.flushPersist();
      if (h.saveError()) throw Error(h.saveError()!);
      const path = '/api/editor/pages/' + encodeURIComponent(page.id);
      const options = { signal: c.signal };
      const lookup = fetch(path + '/link-targets', options)
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null);
      const checked = fetch(path + '/checks', options)
        .then((r) => (r.ok ? r.json() : null))
        .catch(() => null);
      const items = loadLists(page.id, page.root, c.signal);
      const colors = checkColors(page, c.signal);
      const [r, decision] = await Promise.all([
        fetch(path + '/seo', options),
        fetch(path + '/approval', options),
      ]);
      if (!decision.ok) throw Error(t('pages.Review.could_not_check_review_requirements'));
      const state: ApprovalState = await decision.json();
      if (!r.ok) throw Error(t('pages.Review.could_not_check_the_saved'));
      const doc = await r.json();
      if (doc.revision !== state.revision) throw Error(t('pages.Review.the_page_changed_check_the'));
      const result = await lookup;
      const shown = await items;
      const hard = await colors;
      const finished: { findings: Finding[]; drafts?: NamedDraft[] } | null = await checked;
      if (!c.signal.aborted) {
        setApproval(state);
        setTargets(result);
        setLists(shown);
        setReading(hard);
        setFound(finished?.findings ?? null);
        offer(finished?.drafts ?? []);
        choose(chosenAtFirst(finished?.drafts));
        setData(doc);
      }
    }
    load().catch((e) => {
      if (!c.signal.aborted) fail(e.message || t('pages.Review.unable_to_load_page_settings'));
    });
    return () => c.abort();
  }, [page.id, settings, retry]);
  function dismiss() {
    if (saving || !mayClose()) return;
    if (review && settings) showSettings(false);
    else close();
  }
  const publisher = can('publish');
  const template = page.kind === 'item_template';
  const ready = publisher && !!approval && isReady(approval);
  const deciding = !!approval && (approval.can_approve || approval.can_request_changes);
  const go = (headers?: Record<string, string>) => {
    rememberLeft(drafts, also);
    publish(headers, [...also]);
  };
  const checks = data
    ? openFirst([
        ...inspectPage(page.root, data, targets, found ?? [], template, ready ? drafts : []),
        ...only(t('pages.Review.readable_text'), [reading]),
        ...leftovers(page.root, lists),
        ...(found === null ? [[t('pages.Review.finished_page'), t('pages.Review.could_not_check_the_page')]] : []),
      ])
    : [];
  const worst = worstOf(drafts, also);
  const refused = worst === 'stop' || !!found?.some(({ level }) => level === 'stop');
  const warnings = !!worst || checks.some(([, message]) => message);
  return (
    <Dialog
      class={'page-review' + (settings ? ' page-seo' : '')}
      title={settings ? t('pages.Review.page_seo') : t('pages.Review.pre_publish_checklist')}
      onDismiss={dismiss}
    >
      {error ? (
        <p role="alert">
          {error} <Button onClick={() => refresh((n) => n + 1)}>{t('pages.Review.retry')}</Button>
        </p>
      ) : settings ? (
        Panel ? (
          <Panel
            id={page.id}
            writer={writer}
            onSaved={saved}
            onBusy={wait}
          />
        ) : (
          <p>{t('pages.Review.loading_settings')}</p>
        )
      ) : !data ? (
        <p role="status">{t('pages.Review.checking_saved_changes')}</p>
      ) : (
        <>
          <h3>{page.name}</h3>
          {data.public_url ? <p>{data.url}</p> : (
            <AddressPrompt siteId={page.siteId} owner={can('manageSettings')} saved={() => refresh((n) => n + 1)} />
          )}
          <p class="finished-page">
            <a href={`/api/editor/pages/${encodeURIComponent(page.id)}/preview`} target="_blank" rel="noopener">
              {t('pages.Review.preview_the_finished_page')}
            </a>
          </p>
          {Compare ? (
            <Compare id={page.id} revision={data.revision} open={deciding} />
          ) : (
            <p role="status">{t('pages.Review.comparing_with_the_live_page')}</p>
          )}
          {(writer || can('approve')) && approval && (
            <Approval
              id={page.id}
              value={approval}
              update={(next) => {
                setApproval(next);
                decide(true);
              }}
              busy={saving}
              wait={wait}
              publish={publisher ? go : undefined}
            />
          )}
          {ready && <AlsoDrafts drafts={drafts} chosen={also} choose={choose} disabled={saving} />}
          <ul>
            {checks.map(([label, message, tab]) => (
              <li key={label + message}>
                <span class={message ? 'attention' : ''}>{message ? t('pages.Review.review') : t('pages.Review.passed')}</span>
                <div>
                  <strong>{label}</strong>
                  {message && <p>{message}{tab && can('manageAppearance') && <> <a href={'?tab=' + tab}>{t('pages.Review.open', { tab: tabLabel(tab) })}</a></>}</p>}
                </div>
              </li>
            ))}
          </ul>
          <p role="status">
            {refused
              ? t('pages.Review.fix_what_cannot_be_published')
              : warnings ? t('pages.Review.these_recommendations_are_optional') : targets ? t('pages.Review.all_checks_passed') : ''}{' '}
            {publisher
              ? effect(template, also.size)
              : t('pages.Review.visitors_see_the_live_page')}
          </p>
          {ready && <Schedule id={page.id} revision={data.revision} busy={saving} wait={wait} also={also} />}
        </>
      )}
      <footer>
        <Button disabled={saving} onClick={dismiss}>
          {settings ? (review ? t('pages.Review.back_to_checklist') : t('pages.Review.done')) : decided ? t('pages.Review.close') : t('pages.Review.cancel')}
        </Button>
        {!settings && data && (
          <>
            {writer && !template && (
              <Button disabled={saving} onClick={() => mayClose() && showSettings(true)}>
                {t('pages.Review.edit_seo')}
              </Button>
            )}
            {ready && (
              <Button disabled={saving || refused} onClick={() => {
                const later = document.querySelector<HTMLDetailsElement>('.publish-time details');
                if (!later) return;
                later.open = true;
                later.querySelector('input')?.focus();
              }}>
                {t('pages.Review.schedule')}
              </Button>
            )}
            {ready && (
              <Button variant="primary" disabled={saving || refused} onClick={() => go()}>
                {also.size ? t('pages.Review.publish_all', { value: also.size + 1 }) : warnings ? t('pages.Review.publish_anyway') : t('pages.Review.publish_now')}
              </Button>
            )}
          </>
        )}
      </footer>
    </Dialog>
  );
}
