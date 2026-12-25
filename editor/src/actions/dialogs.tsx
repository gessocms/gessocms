import { MakePart } from '../layers/MakePart';
import { LinkPicker } from '../richtext/LinkPicker';
import type { GessoHost, Node, NodeId } from '../state';
import type { Tools } from './list';

/** Choose where a button or a link leads. */
export function lead({ store }: GessoHost, { show, close }: Tools, id: NodeId): void {
  show(<LinkPicker onClose={close} onPick={({ href }) => (close(), store.apply([{ op: 'set', id, prop: 'href', value: href }]))} />);
}

export function makePart({ store }: GessoHost, { show, close }: Tools, node: Node): void {
  const site = store.getState().page?.siteId;
  if (site) show(<MakePart siteId={site} node={node} close={close} />);
}
