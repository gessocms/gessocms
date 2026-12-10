import { store, useDoc } from '../../state';
import type { Node, NodeId } from '../../state';

function firstTextNode(n: Node): { id: NodeId; text: string } | null {
  if (n.kind === 'heading' || n.kind === 'text') return { id: n.id, text: n.props.text };
  for (const c of n.children) {
    const f = firstTextNode(c);
    if (f) return f;
  }
  return null;
}

export function DesignPanel() {
  const { page } = useDoc();
  const field = page ? firstTextNode(page.root) : null;
  if (!field) return <p class="slot-label">Design</p>;
  return (
    <label class="field">
      Text
      <input
        data-doc-input
        value={field.text}
        onInput={(e) =>
          store.apply([{ op: 'set', id: field.id, prop: 'text', value: (e.target as HTMLInputElement).value }])
        }
      />
    </label>
  );
}
