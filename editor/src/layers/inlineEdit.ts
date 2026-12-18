import { sanitizeInline } from '../canvas/sanitize';
import type { Node, Patch } from '../state/types';
import { clipUtf8 } from './blocks';

/** Build the undoable patch for an inline canvas edit. Heading/text may carry sanitized markup. */
export function textEditPatch(node: Node, raw: string): Patch | null {
  if (node.kind === 'link') {
    const value = clipUtf8(raw);
    return node.props.text === value ? null : [{ op: 'set', id: node.id, prop: 'text', value }];
  }
  if (node.kind === 'button') {
    const value = clipUtf8(raw);
    return node.props.label === value ? null : [{ op: 'set', id: node.id, prop: 'label', value }];
  }
  if (node.kind !== 'heading' && node.kind !== 'text') return null;
  const value = clipUtf8(sanitizeInline(raw));
  const rich = /<[a-z]/.test(value);
  const patch: Patch = [];
  if (node.props.text !== value) patch.push({ op: 'set', id: node.id, prop: 'text', value });
  if (rich && !node.props.rich) patch.push({ op: 'set', id: node.id, prop: 'rich', value: true });
  if (!rich && node.props.rich) patch.push({ op: 'unset', id: node.id, prop: 'rich' });
  return patch.length ? patch : null;
}
