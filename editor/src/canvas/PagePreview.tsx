import { useEffect, useRef, useState } from 'preact/hooks';
import type { Node } from '../state/types';
import { boundTree, loadBound } from './bound';
import type { NightNames } from './night';
import { openFrame } from './document';
import { loadSite, onlyPart } from './site';
import { partIds, placeParts } from '../parts/parts';

type Props = {
  pageId: string;
  root: Node;
  title: string;
  /** Keep it out of the tab order. */
  inert?: boolean;
  /** Draw `root` alone, without the header, menu, footer and plugin output. */
  part?: boolean;
  /** The item that an item template is shown with. */
  item?: string;
  /** What surrounds the page, instead of what the server has. It may change. */
  around?: Record<string, unknown>;
  /** Blocks to point out, in a tree whose words carry the marks of versions/dye.ts. Its shared parts are in place already. */
  marks?: string[];
  /** Shown in dark mode, with these names of the site. */
  night?: NightNames;
  /** For what nobody has read yet: it asks no other computer for anything. */
  closed?: boolean;
};

/** A read-only page or item template, drawn as it would publish. */
export function PagePreview({ pageId, root, title, inert, part, item, marks, around: given, night, closed }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  const latest = useRef(given);
  latest.current = given;
  /** Read in the other direction than its design was made for. Known once the frame has the page. */
  const [turned, turn] = useState(false);
  useEffect(() => {
    const frame = ref.current!;
    const abort = new AbortController();
    const site = given ? Promise.resolve(given) : loadSite(pageId, abort.signal);
    const drawn = !marks && partIds(root).length
      ? site.then((around) => placeParts(String(around?.siteId), [root], abort.signal, String(around?.lang ?? ''))).then(([tree]) => tree, () => root)
      : root;
    const bound = boundTree(root) && loadBound(pageId, root, item ? { item } : {}, abort.signal);
    const onMessage = async (e: MessageEvent) => {
      if (e.source !== frame.contentWindow || e.data?.type !== 'gesso:ready') return;
      const [around, values, tree] = await Promise.all([site, bound, drawn]);
      if (abort.signal.aborted) return;
      frame.contentWindow?.postMessage({ type: 'gesso:site', site: part ? onlyPart(around) : (latest.current ?? around) }, '*');
      frame.contentWindow?.postMessage({ type: 'gesso:tree', tree, bound: values, preview: true, marks, dyed: !!marks }, '*');
      turn(around?.mirrored === true);
    };
    addEventListener('message', onMessage);
    openFrame(frame, closed);
    return () => {
      abort.abort();
      removeEventListener('message', onMessage);
    };
  }, [pageId, root, item, closed]);
  // Before the frame is ready nobody listens, and it starts with the latest.
  useEffect(() => {
    if (given) ref.current?.contentWindow?.postMessage({ type: 'gesso:site', site: given }, '*');
  }, [given]);
  const wasDark = useRef(false);
  useEffect(() => {
    if (!night && !turned && !wasDark.current) return;
    wasDark.current = !!night;
    const send = (needs?: object) => ref.current?.contentWindow?.postMessage({ type: 'gesso:shown', dark: !!night, night: needs }, '*');
    if (!night && !turned) return send();
    const url = './night.js';
    const load: Promise<typeof import('./night')> = import.meta.env.DEV ? import('./night') : import(/* @vite-ignore */ url);
    let gone = false;
    load.then((m) => gone || send(m.besides([root], night, turned)), () => {});
    return () => void (gone = true);
  }, [night, root, turned]);
  return <iframe ref={ref} title={title} sandbox="allow-scripts" referrerpolicy="no-referrer" tabIndex={inert ? -1 : 0} />;
}
