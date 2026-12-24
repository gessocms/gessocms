import { sanitizeInline } from '../canvas/sanitize';
import type { Node, Patch } from '../state/types';
import { clipUtf8 } from './basics';

/** Text for a block without markup, which is shown as it is and not as HTML. */
const plain = (html: string) =>
  html.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&amp;/g, '&');

/** Build the undoable patch for an inline canvas edit. Heading/text may carry sanitized markup. */
export function textEditPatch(node: Node, raw: string): Patch | null {
  if (node.kind === 'link' || node.kind === 'accordion') {
    const value = clipUtf8(raw);
    return node.props.text === value ? null : [{ op: 'set', id: node.id, prop: 'text', value }];
  }
  if (node.kind === 'button') {
    const value = clipUtf8(raw);
    return node.props.label === value ? null : [{ op: 'set', id: node.id, prop: 'label', value }];
  }
  if (node.kind !== 'heading' && node.kind !== 'text') return null;
  // A browser writes the space at the end of what you type as a no-break space.
  const html = sanitizeInline(raw).replace(/\u00a0$/, ' ');
  const rich = /<[a-z]/.test(html);
  const value = clipUtf8(rich ? html : plain(html));
  const patch: Patch = [];
  if (node.props.text !== value) patch.push({ op: 'set', id: node.id, prop: 'text', value });
  if (rich && !node.props.rich) patch.push({ op: 'set', id: node.id, prop: 'rich', value: true });
  if (!rich && node.props.rich) patch.push({ op: 'unset', id: node.id, prop: 'rich' });
  return patch.length ? patch : null;
}
