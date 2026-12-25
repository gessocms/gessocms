import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import type { Names } from '../look/names';
import { placeParts } from '../parts/parts';
import type { Node } from '../state/types';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { Problem, useLoaded } from '../ui/loaded';
import { describeBlocks } from '../versions/describe';
import { dyeTree, unfold } from '../versions/dye';
import { withoutOutside, type Brought } from './model';
import { t } from '../words';

const WIDE = 1280;
const NARROW = 390;

/** A page at the real width of a screen, made smaller until it fits. */
function Sized({ width, children }: { width: number; children: preact.ComponentChildren }) {
  const box = useRef<HTMLDivElement>(null);
  const [scale, size] = useState(0);
  useEffect(() => {
    const watch = new ResizeObserver(([entry]) => size(Math.min(1, entry.contentRect.width / width)));
    watch.observe(box.current!);
    return () => watch.disconnect();
  }, [width]);
  return (
    <div class="side-page" ref={box}>
      {scale > 0 && <div style={{ width: width + 'px', height: 100 / scale + '%', transform: `scale(${scale})` }}>{children}</div>}
    </div>
  );
}

/** One page as it is and as it would be, drawn as it publishes. It asks no other computer for anything. */
export function Sides({ siteId, pageId, before, after, pictures, files, load }: {
  siteId: string;
  pageId: string;
  /** `null` for a new page. */
  before: Node | null;
  after: Node;
  /** Pictures of other sites that somebody asked for, by their address. */
  pictures: Readonly<Record<string, string>>;
  /** Files that come with the suggestion. */
  files: Brought[];
  load: (url: string) => Promise<void>;
}) {
  const [phone, narrow] = useState(() => innerWidth < 640);
  const [dark, darken] = useState(false);
  const names = useLoaded((signal) => request<Names>(`/sites/${encodeURIComponent(siteId)}/design`, { signal }), [siteId]).value;
  const { value: placed, error } = useLoaded((signal) => placeParts(siteId, before ? [after, before] : [after], signal), [before, after]);
  const drawn = useMemo(() => {
    if (!placed) return undefined;
    const missing = new Set<string>();
    const clean = (node: Node) => withoutOutside(node, pictures, missing, files);
    const [now, was] = [clean(placed[0]!), placed[1] && clean(placed[1])];
    const dyed = was && dyeTree(was, now);
    const old = was ? describeBlocks(was, now).filter(({ kind }) => kind !== 'added').map(({ id }) => id) : [];
    return { now: dyed?.root ?? now, marks: dyed?.marks ?? [], was: was && unfold(was, (id) => old.includes(id)), old, missing: [...missing] };
  }, [placed, pictures, files]);
  if (error) return <Problem>{error}</Problem>;
  if (!drawn) return <Skeleton label={t('suggest.sides.loading')} lines={8} />;
  const width = phone ? NARROW : WIDE;
  const frame = (root: Node, marks: string[], title: string) => (
    <Sized key={width} width={width}><PagePreview pageId={pageId} root={root} marks={marks} title={title} night={dark ? names : undefined} closed /></Sized>
  );
  return (
    <>
      <div class="view-toggle" role="group" aria-label={t('collections.ItemPanels.screen')}>
        <button type="button" aria-pressed={!phone} onClick={() => narrow(false)}>{t('collections.ItemPanels.desktop')}</button>
        <button type="button" aria-pressed={phone} onClick={() => narrow(true)}>{t('collections.ItemPanels.phone')}</button>
      </div>
      {names?.own.dark && <div class="view-toggle" role="group" aria-label={t('look.LookPreview.light') + ' / ' + t('look.LookPreview.dark')}>
        <button type="button" aria-pressed={!dark} onClick={() => darken(false)}>{t('look.LookPreview.light')}</button>
        <button type="button" aria-pressed={dark} onClick={() => darken(true)}>{t('look.LookPreview.dark')}</button>
      </div>}
      <div class={phone ? 'sides is-phone' : 'sides'}>
        {drawn.was && <figure><figcaption>{t('suggest.now')}</figcaption>{frame(drawn.was, drawn.old, t('suggest.now'))}</figure>}
        <figure><figcaption>{t('suggest.then')}</figcaption>{frame(drawn.now, drawn.marks, t('suggest.then'))}</figure>
      </div>
      {drawn.missing.length > 0 && (
        <div class="sides-missing">
          <p>{t('suggest.outside.missing', { count: drawn.missing.length })}</p>
          <ul>{drawn.missing.map((url) => <li key={url}><code>{url}</code><Load load={() => load(url)} url={url} /></li>)}</ul>
        </div>
      )}
    </>
  );
}

/** The one thing in a review that contacts another site: a person presses it, and the server asks. */
export function Load({ url, load }: { url: string; load: () => Promise<void> }) {
  const [busy, wait] = useState(false);
  const [failed, fail] = useState('');
  return (
    <>
      <Button disabled={busy} aria-label={`${t('suggest.outside.load')}: ${url}`} onClick={() => {
        wait(true);
        fail('');
        void load().catch((cause) => fail(messageOf(cause))).finally(() => wait(false));
      }}>{busy ? t('suggest.outside.loading') : t('suggest.outside.load')}</Button>
      {failed && <span class="field-error" role="alert">{failed}</span>}
    </>
  );
}
