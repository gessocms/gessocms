import { useEffect, useState } from 'preact/hooks';
import type { Page, Node } from '../state/types';
import { Button, Dialog } from '../ui/controls';
import type { Metadata, Snapshot } from './Metadata';

export function inspectPage(root: Node, { title, metadata }: Snapshot) {
  let headings = 0,
    missing = 0,
    alt = 0,
    links = 0;
  function visit(n: Node) {
    if (n.kind === 'heading' && n.props.level === 1 && n.props.text.trim()) headings++;
    if (n.kind === 'image') {
      if (!n.props.src?.trim()) missing++;
      else if (!n.props.alt?.trim()) alt++;
    }
    if (n.kind === 'link' || n.kind === 'button') {
      const href = n.props.href?.trim();
      if (!href || href === '#') links++;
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
      links ? `${links} ${links === 1 ? 'destination is' : 'destinations are'} missing or set to #.` : '',
    ],
  ];
}

function missingSources(count: number) {
  return `${count} ${count === 1 ? 'image needs' : 'images need'} a source.`;
}

type Props = {
  page: Page;
  writer: boolean;
  review: boolean;
  close: () => void;
  publish: () => void;
  saved: () => void;
};

export function Review({ page, writer, review, close, publish, saved }: Props) {
  const [settings, showSettings] = useState(!review);
  const [Panel, mount] = useState<typeof Metadata>();
  const [error, fail] = useState('');
  const [data, setData] = useState<Snapshot>();
  const [retry, refresh] = useState(0);
  const [dirty, mark] = useState(false);
  const [saving, wait] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    document.querySelector('.page-review')?.scrollTo(0, 0);
    fail('');
    setData(undefined);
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
      const r = await fetch('/api/editor/pages/' + encodeURIComponent(page.id) + '/seo', {
        signal: c.signal,
      });
      if (!r.ok) throw Error('Could not check the saved draft.');
      const doc = await r.json();
      if (!c.signal.aborted) setData(doc);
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
  const checks = data ? inspectPage(page.root, data) : [];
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
          <p>{data.url}</p>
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
            {warnings ? 'These recommendations are optional.' : 'All checks passed.'} Publishing updates the
            live snapshot. Export again to update static files.
          </p>
        </>
      )}
      <footer>
        <Button disabled={saving} onClick={dismiss}>
          {settings ? (review ? 'Back to checklist' : 'Done') : 'Cancel'}
        </Button>
        {!settings && data && (
          <>
            <Button onClick={() => showSettings(true)}>Edit SEO</Button>
            <Button variant="primary" disabled={!writer} onClick={publish}>
              {warnings ? 'Publish anyway' : 'Publish now'}
            </Button>
          </>
        )}
      </footer>
    </Dialog>
  );
}
