import { createContext, type ComponentChildren } from 'preact';
import { useContext, useEffect, useMemo, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { loadSite } from '../canvas/site';
import type { Names } from '../look/names';
import { useNames } from '../look/site';
import { placeParts } from '../parts/parts';
import type { Node } from '../state/types';
import { Button } from '../ui/controls';
import { Both } from '../versions/Both';
import {
  describeBlocks,
  describeSettings,
  wordDiff,
  type BlockChange,
  type Detail,
  type PageSettings,
} from '../versions/describe';
import { StyleValue } from '../versions/StyleValue';
import './changes.css';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Against, wordsOf, type Decided, type Side as Beside } from './Against';
import { t } from '../words';

type Side = PageSettings & { root: Node };
type Comparison = { revision: string; draft: Side; live: Side | null; looked?: (Side & Decided) | null; approved?: (Side & Decided) | null };

const KINDS: Record<BlockChange['kind'], string> = {
  added: t('pages.Changes.added'),
  removed: t('pages.Changes.removed'),
  edited: t('pages.Changes.changed'),
  moved: t('pages.Changes.moved'),
};
/** Blocks shown before the button that shows the rest. */
const FIRST = 20;

/** What the text beside that of the draft is. */
const Before = createContext(t('versions.history.now'));
/** What the site calls its colors and sizes, once a line needs them. */
const SiteNames = createContext<Names | undefined>(undefined);

function Value({ detail, side }: { detail: Detail; side: 'before' | 'after' }) {
  const value = detail[side];
  const names = useContext(SiteNames);
  if (detail.css) return <StyleValue value={value} names={names} />;
  if (!value) return <em>{t('pages.Changes.nothing')}</em>;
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
        <small>{useContext(Before)}</small>
        <p>
          <Value detail={detail} side="before" />
        </p>
      </div>
      <div>
        <small>{t('versions.history.draft')}</small>
        <p>
          <Value detail={detail} side="after" />
        </p>
      </div>
    </div>
  );
}

function Pages({ id, live, draft, closed }: { id: string; live: Node; draft: Node; closed: boolean }) {
  const before = useContext(Before);
  const { value, error } = useLoaded(async (signal) => {
    const site = await loadSite(id, signal);
    return placeParts(String(site?.siteId), [live, draft], signal, String(site?.lang ?? ''));
  }, [live, draft]);
  if (error) return <Problem>{t('versions.history.versionFailed')}</Problem>;
  if (!value) return <Skeleton label={t('versions.history.loading')} />;
  return <Both pageId={id} closed={closed} roots={[value[0]!, value[1]!]} titles={[before, t('versions.history.draft')]} />;
}

/** What this draft would change on the page that visitors see now. */
export function Changes({ id, revision, closed, children }: {
  id: string;
  revision: string;
  /** Nobody has read this draft of an app yet. */
  closed?: boolean;
  /** What to do about them. */
  children?: ComponentChildren;
}) {
  const [both, setBoth] = useState<Comparison>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    setError('');
    request<Comparison>(`/pages/${encodeURIComponent(id)}/comparison`, { signal: controller.signal }).then(
      (found) => {
        if (controller.signal.aborted) return;
        // What is approved below has to be what is shown here.
        if (found.revision !== revision) setError(t('versions.history.moved'));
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
      <LoadError retry={() => retry(attempt + 1)}>{t('versions.history.versionFailed')}</LoadError>
    );
  }
  if (!both) return <Skeleton label={t('versions.history.loading')} />;
  return (
    <Against live={!!both.live} looked={both.looked} approved={both.approved}>
      {(side) => <Since key={side} id={id} side={side} from={both[side] ?? undefined} draft={both.draft} closed={!!closed}>{children}</Since>}
    </Against>
  );
}

function Since({ id, side, from: live, draft, closed, children }: { id: string; side: Beside; from?: Side; draft: Side; closed: boolean; children?: ComponentChildren }) {
  const [all, showAll] = useState(false);
  const [pages, showPages] = useState(false);
  const blocks = useMemo(() => (live ? describeBlocks(live.root, draft.root) : []), [live, draft]);
  const names = useNames(blocks.some(({ details }) => details.some(({ css }) => css)) ? globalThis.__gesso?.store.getState().page?.siteId : undefined);
  if (!live) return <p>{t('versions.history.notLive')}</p>;
  const settings = describeSettings(live, draft);
  const count = settings.length + blocks.length;
  const words = wordsOf(side);
  const list = !count ? <p>{words.same}</p> : (
    <SiteNames.Provider value={names}><div class="page-changes">
      <h3>{words.title(count)}</h3>
      <ol>
        {settings.length > 0 && (
          <li>
            <h4>{t('versions.history.settings')}</h4>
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
        <Button onClick={() => showAll(true)}>{t('pages.Changes.show_more', { value: blocks.length - FIRST })}</Button>
      )}
      <div class="panel-actions">
        <Button variant="ghost" aria-expanded={pages} onClick={() => showPages(!pages)}>
          {pages ? t('versions.history.hideBoth') : t('versions.history.showBoth')}
        </Button>
        {side === 'live' && children}
      </div>
      {pages && <Pages id={id} live={live.root} draft={draft.root} closed={closed} />}
    </div></SiteNames.Provider>
  );
  return <Before.Provider value={words.before}>{list}</Before.Provider>;
}
