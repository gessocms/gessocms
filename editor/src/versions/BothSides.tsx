import { useEffect, useMemo, useRef } from 'preact/hooks';
import { PagePreview } from '../canvas/PagePreview';
import type { Node } from '../state/types';
import { dyeSides } from './sides';

/** Two states of a page beside each other. Both begin where they first differ, and scroll together. Their shared parts are in place. */
export default function BothSides({ pageId, closed, roots, titles }: { pageId: string; closed: boolean; roots: [before: Node, after: Node]; titles: [string, string] }) {
  const box = useRef<HTMLDivElement>(null);
  const sides = useMemo(() => dyeSides(...roots), roots);
  useEffect(() => {
    const along = ({ source, data }: MessageEvent) => {
      if (data?.type !== 'gesso:scrolled') return;
      const frames = [...box.current!.querySelectorAll('iframe')].map((frame) => frame.contentWindow);
      const at = frames.indexOf(source as Window);
      if (at >= 0) frames[1 - at]?.postMessage({ type: 'gesso:scroll', by: data.by }, '*');
    };
    addEventListener('message', along);
    return () => removeEventListener('message', along);
  }, []);
  return (
    <div class="version-previews" ref={box}>
      {sides.map(({ root, marks }, i) => (
        <figure key={i}>
          <figcaption>{titles[i]}</figcaption>
          <PagePreview pageId={pageId} root={root} marks={marks} closed={closed} title={titles[i]!} />
        </figure>
      ))}
    </div>
  );
}
