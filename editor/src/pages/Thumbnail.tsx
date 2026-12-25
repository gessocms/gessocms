import { useEffect, useRef, useState } from 'preact/hooks';
import { PagePreview } from '../canvas/PagePreview';
import type { Page } from '../state/types';
import { t } from '../words';

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch('/api/editor/' + path, { signal });
  if (!res.ok) throw new Error();
  return res.json();
}


// Only mount a sandbox while the card is near the viewport. The same static
// document as the editor receives the tree as data, never as HTML.
function Frame({ page, large = false }: { page: { id: string }; large?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [visible, show] = useState(false);
  const [source, setSource] = useState<Pick<Page, 'root' | 'standing'>>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => show(entry.isIntersecting), { rootMargin: '100px' });
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (!visible || source) return;
    const controller = new AbortController();
    void read<Pick<Page, 'root' | 'standing'>>('pages/' + encodeURIComponent(page.id), controller.signal).then((data) => {
      if (!controller.signal.aborted) setSource(data);
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [visible, source, page.id]);
  return <div class={large ? 'draft-frame' : 'thumbnail'} ref={box} aria-hidden={!large}>
    {visible && source ? <PagePreview pageId={page.id} root={source.root} closed={!!source.standing?.unreadBy} title={large ? t('pages.Library.draft_preview') : t('pages.Library.draft_thumbnail')} inert={!large} /> : failed ? t('pages.Library.preview_unavailable') : null}
  </div>;
}

/** The picture of a page on its card. */
export const Thumbnail = ({ page }: { page: { id: string } }) => <Frame page={page} />;
/** The page itself, to look at. */
export const PageFrame = ({ page }: { page: { id: string } }) => <Frame page={page} large />;
