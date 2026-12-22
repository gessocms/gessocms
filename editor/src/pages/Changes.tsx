import { useEffect, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import type { Node } from '../state/types';
import { Button } from '../ui/controls';
import {
  describeBlocks,
  describeSettings,
  wordDiff,
  type BlockChange,
  type Detail,
  type PageSettings,
} from '../versions/describe';
import './changes.css';

type Side = PageSettings & { root: Node };
type Comparison = { revision: string; draft: Side; live: Side | null };

const KINDS: Record<BlockChange['kind'], string> = {
  added: 'Added',
  removed: 'Removed',
  edited: 'Changed',
  moved: 'Moved',
};
/** Blocks shown before the button that shows the rest. */
const FIRST = 20;

function Value({ detail, side }: { detail: Detail; side: 'before' | 'after' }) {
  const value = detail[side];
  if (!value) return <em>Nothing</em>;
  if (detail.image && value.startsWith('/media/')) return <img src={value} alt="" loading="lazy" />;
  if (!detail.before || !detail.after) return <>{value}</>;
  const { start, was, now, end } = wordDiff(detail.before, detail.after);
  const changed = side === 'before' ? was : now;
  return (
    <>
      {start}
      {changed && (side === 'before' ? <del>{changed}</del> : <ins>{changed}</ins>)}
      {end}
    </>
  );
}

function Row({ detail }: { detail: Detail }) {
  return (
    <div class="change-row">
      <h5>{detail.what}</h5>
      <div>
        <small>Live now</small>
        <p>
          <Value detail={detail} side="before" />
        </p>
      </div>
      <div>
        <small>In this draft</small>
        <p>
          <Value detail={detail} side="after" />
        </p>
      </div>
    </div>
  );
}

/** What this draft would change on the page that visitors see now. */
export function Changes({ id, revision, open }: { id: string; revision: string; open: boolean }) {
  const [both, setBoth] = useState<Comparison>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  const [all, showAll] = useState(false);
  const [pages, showPages] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    setError('');
    request<Comparison>(`/pages/${encodeURIComponent(id)}/comparison`, { signal: controller.signal }).then(
      (found) => {
        if (controller.signal.aborted) return;
        // What is approved below has to be what is shown here.
        if (found.revision !== revision) setError('The page changed. Close this and check the draft again.');
        else setBoth(found);
      },
      (cause) => {
        if (!controller.signal.aborted) setError(messageOf(cause));
      },
    );
    return () => controller.abort();
  }, [id, revision, attempt]);

  if (error) {
    return (
      <p role="alert">
        {error} <Button onClick={() => retry(attempt + 1)}>Retry</Button>
      </p>
    );
  }
  if (!both) return <p role="status">Comparing with the live page…</p>;
  const { live, draft } = both;
  if (!live) return <p>This page is not live yet, so everything on it is new.</p>;
  const settings = describeSettings(live, draft);
  const blocks = describeBlocks(live.root, draft.root);
  const count = settings.length + blocks.length;
  if (!count) return <p>This draft is the same as the live page.</p>;
  return (
    <details class="page-changes" open={open}>
      <summary>
        {count} {count === 1 ? 'change' : 'changes'} to the live page
      </summary>
      <ol>
        {settings.length > 0 && (
          <li>
            <h4>Page settings</h4>
            {settings.map((detail) => (
              <Row key={detail.what} detail={detail} />
            ))}
          </li>
        )}
        {blocks.slice(0, all ? undefined : FIRST).map((block) => (
          <li key={block.id}>
            <h4>
              <span data-kind={block.kind}>{KINDS[block.kind]}</span> {block.title}
            </h4>
            {block.details.map((detail) => (
              <Row key={detail.what} detail={detail} />
            ))}
          </li>
        ))}
      </ol>
      {!all && blocks.length > FIRST && (
        <Button onClick={() => showAll(true)}>Show {blocks.length - FIRST} more</Button>
      )}
      <Button aria-expanded={pages} onClick={() => showPages(!pages)}>
        {pages ? 'Hide both pages' : 'Show both pages'}
      </Button>
      {pages && (
        <div class="version-previews">
          <figure>
            <figcaption>Live now</figcaption>
            <PagePreview pageId={id} root={live.root} title="Live page preview" />
          </figure>
          <figure>
            <figcaption>This draft</figcaption>
            <PagePreview pageId={id} root={draft.root} title="Draft preview" />
          </figure>
        </div>
      )}
    </details>
  );
}
