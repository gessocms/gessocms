import { pageName } from './pageName';
import { useEffect, useMemo, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import type { Node } from '../state/types';
import { Button, Input, Select } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import type { Component, Data } from './Appearance';
import { sections } from './sections';
import './components.css';

const MAX = 20;
const BATCH = 12;

/** Saved parts of pages: to insert a copy of, or to show around every page. */
export function Components({ draft, change, errors }: { draft: Data; change: (draft: Data) => void; errors: FieldErrors }) {
  const [offset, move] = useState(0);
  const [batch, setBatch] = useState<{ pages: { id: string; name: string; slug: string }[]; more: boolean }>();
  const [source, setSource] = useState('');
  const [root, setRoot] = useState<Node>();
  const [part, setPart] = useState('');
  const [name, setName] = useState('');
  const [error, setError] = useState('');
  useUnsaved(!!name.trim());

  useEffect(() => {
    const c = new AbortController();
    setError('');
    request<NonNullable<typeof batch>>(`/dashboard/pages?offset=${offset}`, { signal: c.signal }).then(
      setBatch,
      (cause) => c.signal.aborted || setError('Could not load your pages. ' + messageOf(cause)),
    );
    return () => c.abort();
  }, [offset]);
  useEffect(() => {
    setRoot(undefined);
    setPart('');
    if (!source) return;
    const c = new AbortController();
    setError('');
    request<{ root: Node }>('/pages/' + encodeURIComponent(source), { signal: c.signal }).then(
      (page) => setRoot(page.root),
      (cause) => c.signal.aborted || setError('Could not load this page. ' + messageOf(cause)),
    );
    return () => c.abort();
  }, [source]);

  const parts = useMemo(() => (root ? sections(root) : []), [root]);
  const chosen = parts.find(({ node }) => node.id === part);
  const alone = useMemo<Node | undefined>(
    () => chosen && { id: 'part', kind: 'page', props: {}, children: [chosen.node] },
    [chosen],
  );
  const turn = (to: number) => {
    setSource('');
    move(to);
  };
  const edit = (i: number, next: Partial<Component>) =>
    change({ ...draft, components: draft.components.map((entry, j) => (j === i ? { ...entry, ...next } : entry)) });

  return (
    <section>
      <h1>Components</h1>
      <p>Save a section of a page to insert copies of it with Build → Add block, or to show it above or below every page.</p>
      {error && <p role="alert">{error}</p>}
      <div class="ap-add">
        <label>
          Page
          <Select value={source} disabled={!batch} onChange={(e) => setSource(e.currentTarget.value)}>
            <option value="">{batch ? 'Choose a page' : 'Loading pages…'}</option>
            {batch?.pages.map((page) => (
              <option key={page.id} value={page.id}>
                {pageName(page, batch.pages, (each) => each.name)}
              </option>
            ))}
          </Select>
        </label>
        <label>
          Section
          <Select value={part} disabled={!parts.length} onChange={(e) => setPart(e.currentTarget.value)}>
            <option value="">
              {root ? (parts.length ? 'Choose a section' : 'This page is empty') : source && !error ? 'Loading sections…' : 'Choose a page first'}
            </option>
            {parts.map(({ node, name }) => (
              <option key={node.id} value={node.id}>
                {name}
              </option>
            ))}
          </Select>
        </label>
      </div>
      {(offset > 0 || batch?.more) && (
        <div class="ap-pages">
          <Button disabled={!offset} onClick={() => turn(offset - BATCH)}>
            Previous pages
          </Button>
          <Button disabled={!batch?.more} onClick={() => turn(offset + BATCH)}>
            More pages
          </Button>
        </div>
      )}
      {chosen && alone && (
        <div class="part-preview">
          <PagePreview key={part} pageId={source} root={alone} title={`Preview of ${chosen.name}`} part />
        </div>
      )}
      <div class="ap-add">
        <label>
          Component name
          <Input maxLength={60} value={name} placeholder="Call to action" onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        <Button
          disabled={!chosen || !name.trim() || draft.components.length >= MAX}
          onClick={() => {
            const next: Component = { name: name.trim(), node: chosen!.node, placement: 'library' };
            change({ ...draft, components: [...draft.components, next] });
            setName('');
          }}
        >
          Add component
        </Button>
      </div>
      {draft.components.length >= MAX && <p>A site can have {MAX} components. Delete one to add another.</p>}
      <h2>Your components</h2>
      {draft.components.length ? (
        <p>To update one, choose the new section above, then Replace.</p>
      ) : (
        <p>None yet. Choose a section above and give it a name.</p>
      )}
      {draft.components.map((component, i) => (
        <div class="ap-row">
          <Input
            aria-label="Component name"
            maxlength={60}
            value={component.name}
            onInput={(e) => edit(i, { name: e.currentTarget.value })}
            {...errors.at(`components.${i}`)}
          />
          <Select
            aria-label={`Where ${component.name} shows`}
            value={component.placement}
            onChange={(e) => edit(i, { placement: e.currentTarget.value as Component['placement'] })}
          >
            <option value="library">Library only</option>
            <option value="header">Above every page</option>
            <option value="footer">Below every page</option>
          </Select>
          <Button aria-label={`Replace ${component.name}`} disabled={!chosen} onClick={() => edit(i, { node: chosen!.node })}>
            Replace
          </Button>
          <Button
            variant="danger"
            aria-label={`Delete ${component.name}`}
            onClick={() =>
              confirm(`Delete ${component.name}?`) &&
              change({ ...draft, components: draft.components.filter((_, j) => j !== i) })
            }
          >
            Delete
          </Button>
          {errors.note(`components.${i}`)}
        </div>
      ))}
    </section>
  );
}
