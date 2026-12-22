import { Approval, isReady, type ApprovalState } from './Approval';
import { Schedule } from './Schedule';
import { useEffect, useState } from 'preact/hooks';
import type { Page, Node } from '../state/types';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { AddressPrompt } from './Address';
import { HOSTS } from './liveApi';
import type { Metadata, Snapshot } from './Metadata';

type LinkTargets = {
  /** Absent for a template. */
  current: string | null;
  published: string[];
  drafts: string[];
  redirects: string[];
  /** Old addresses that a host cannot forward. */
  unsupported?: { host: string; sources: string[] }[];
};
/** A page of this site, as opposed to a file or something the server answers. */
const PAGE_PATH = /^\/(?!(?:media|api)\/)([a-z0-9-]+(?:\/[a-z0-9-]+)*)\/?$/;

export function inspectPage(root: Node, { title, metadata }: Snapshot, targets?: LinkTargets | null) {
  const live = new Set<string | null>(targets && [targets.current, ...targets.published, ...targets.redirects]);
  const drafts = new Set(targets?.drafts);
  const missingPages = new Set<string>();
  const draftPages = new Set<string>();
  let headings = 0,
    missing = 0,
    alt = 0,
    links = 0,
    embeds = 0;
  function visit(n: Node) {
    if (n.kind === 'heading' && n.props.level === 1 && n.props.text.trim()) headings++;
    if (n.kind === 'image') {
      if (!n.props.src?.trim()) missing++;
      else if (!n.props.alt?.trim()) alt++;
    }
    if (n.kind === 'embed' && !n.props.href?.trim()) embeds++;
    if (n.kind === 'link' || n.kind === 'button') {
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
  const name = metadata.title.trim() || title.trim();
  return [
    ['Search title', !name ? 'Add a title.' : name.length > 60 ? 'Consider a shorter title.' : ''],
    ['Meta description', metadata.description.trim() ? '' : 'Add a search summary.'],
    ['Search visibility', metadata.noindex ? 'This page asks search engines to exclude it.' : ''],
    [
      'Main heading',
      headings === 1 ? '' : headings ? 'Review multiple H1 headings.' : 'Add one descriptive H1.',
    ],
    [
      'Images',
      missing
        ? missingSources(missing)
        : alt
          ? `Review missing alt text on ${alt} ${alt === 1 ? 'image' : 'images'}. Decorative images may stay blank.`
          : '',
    ],
    [
      'Links and buttons',
      [
        targets === null ? 'Could not verify internal link destinations.' : '',
        links ? `${links} ${links === 1 ? 'destination is' : 'destinations are'} missing or set to #.` : '',
        missingPages.size ? `Fix links to missing pages (${[...missingPages].join(', ')}).` : '',
        draftPages.size
          ? `Publish these draft destinations or update their links (${[...draftPages].join(', ')}).`
          : '',
      ]
        .filter(Boolean)
        .join(' '),
    ],
    ...embedsLeft(embeds),
    ...(targets?.unsupported ?? []).map(({ host, sources }) => [
      'Old addresses',
      `Not forwarded on ${HOSTS[host] ?? host}: ${sources.slice(0, 5).join(', ')}${
        sources.length > 5 ? ` and ${sources.length - 5} more` : ''
      }. Links to them find no page there.`,
    ]),
  ];
}

const embedsLeft = (n: number) =>
  n ? [['Embeds', `${n} ${n === 1 ? 'embed has' : 'embeds have'} no link yet and will not be published.`]] : [];

function missingSources(count: number) {
  return `${count} ${count === 1 ? 'image needs' : 'images need'} a source.`;
}

type Props = {
  page: Page;
  review: boolean;
  close: () => void;
  /** `headers` come with an owner's decision to skip the approval. */
  publish: (headers?: Record<string, string>) => void;
  saved: () => void;
};

export function Review({ page, review, close, publish, saved }: Props) {
  const writer = can('edit');
  const [settings, showSettings] = useState(!review);
  const [Panel, mount] = useState<typeof Metadata>();
  const [error, fail] = useState('');
  const [data, setData] = useState<Snapshot>();
  const [approval, setApproval] = useState<ApprovalState>();
  const [targets, setTargets] = useState<LinkTargets | null>();
  const [retry, refresh] = useState(0);
  const [dirty, mark] = useState(false);
  const [saving, wait] = useState(false);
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
      const [r, decision] = await Promise.all([
        fetch(path + '/seo', options),
        fetch(path + '/approval', options),
      ]);
      if (!decision.ok) throw Error('Could not check review requirements.');
      const state: ApprovalState = await decision.json();
      if (!r.ok) throw Error('Could not check the saved draft.');
      const doc = await r.json();
      if (doc.revision !== state.revision) throw Error('The page changed. Check the draft again.');
      const result = await lookup;
      if (!c.signal.aborted) {
        setApproval(state);
        setTargets(result);
        setData(doc);
      }
    }
    load().catch((e) => {
      if (!c.signal.aborted) fail(e.message || 'Unable to load page settings.');
    });
    return () => c.abort();
  }, [page.id, settings, retry]);
  function dismiss() {
    if (saving || (dirty && !confirm('Discard unsaved SEO changes?'))) return;
    mark(false);
    if (review && settings) showSettings(false);
    else close();
  }
  const ready = can('publish') && !!approval && isReady(approval);
  const checks = data ? inspectPage(page.root, data, targets) : [];
  const warnings = checks.filter(([, message]) => message).length;
  return (
    <Dialog
      class={'page-review' + (settings ? ' page-seo' : '')}
      title={settings ? 'Page SEO' : 'Pre-publish checklist'}
      onDismiss={dismiss}
    >
      {error ? (
        <p role="alert">
          {error} <Button onClick={() => refresh((n) => n + 1)}>Retry</Button>
        </p>
      ) : settings ? (
        Panel ? (
          <Panel
            id={page.id}
            writer={writer}
            onSaved={saved}
            onStatus={(changed, busy) => {
              mark(changed);
              wait(busy);
            }}
          />
        ) : (
          <p>Loading settings…</p>
        )
      ) : !data ? (
        <p role="status">Checking saved changes…</p>
      ) : (
        <>
          <h3>{page.name}</h3>
          {data.public_url ? <p>{data.url}</p> : (
            <AddressPrompt siteId={page.siteId} owner={can('manageSettings')} saved={() => refresh((n) => n + 1)} />
          )}
          {(writer || can('approve')) && approval && (
            <Approval
              id={page.id}
              value={approval}
              update={setApproval}
              busy={saving}
              wait={wait}
              publish={can('publish') ? publish : undefined}
            />
          )}
          <ul>
            {checks.map(([label, message]) => (
              <li key={label}>
                <span class={message ? 'attention' : ''}>{message ? 'Review' : 'Passed'}</span>
                <div>
                  <strong>{label}</strong>
                  {message && <p>{message}</p>}
                </div>
              </li>
            ))}
          </ul>
          <p role="status">
            {warnings ? 'These recommendations are optional.' : targets ? 'All checks passed.' : ''}{' '}
            Publishing replaces what visitors see on this page. Other pages stay as they are.
          </p>
          {ready && <Schedule id={page.id} revision={data.revision} busy={saving} wait={wait} />}
        </>
      )}
      <footer>
        <Button disabled={saving} onClick={dismiss}>
          {settings ? (review ? 'Back to checklist' : 'Done') : 'Cancel'}
        </Button>
        {!settings && data && (
          <>
            <Button disabled={saving} onClick={() => showSettings(true)}>
              Edit SEO
            </Button>
            {ready && (
              <Button variant="primary" disabled={saving} onClick={() => publish()}>
                {warnings ? 'Publish anyway' : 'Publish now'}
              </Button>
            )}
          </>
        )}
      </footer>
    </Dialog>
  );
}
