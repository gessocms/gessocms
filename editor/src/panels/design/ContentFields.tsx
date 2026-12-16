import { useLayoutEffect, useState } from 'preact/hooks';
import type { Node } from '../../state';
import { host } from './host';

function EditField({ id, prop, label, value = '' }: {
  id: string; prop: 'text' | 'label' | 'href' | 'alt'; label: string; value?: string;
}) {
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState('');
  useLayoutEffect(() => { setDraft(value); setError(''); }, [value, id]);
  const save = (input: string) => {
    const next = prop === 'href' ? input.trim() : input;
    if (next === value) return;
    if (prop === 'href' && (!/^(https?:\/\/|mailto:|tel:|\/(?!\/)|#)/i.test(next) || /[\s<>"'\\\x00-\x1f\x7f]/.test(next))) {
      setError('Enter a URL, /path, #anchor, mailto: or tel: link.');
      return;
    }
    if (new TextEncoder().encode(next).length > 32768) {
      setError('Shorten this value to 32 KiB or less.');
      return;
    }
    host().store.apply([{ op: 'set', id, prop, value: next }]);
    setError('');
  };
  return <label class="field copy-field">
    {label}
    <textarea rows={prop === 'text' ? 3 : 1} value={draft} onInput={e => setDraft(e.currentTarget.value)}
      onBlur={e => save(e.currentTarget.value)} onKeyDown={e => {
        if (e.key === 'Escape') { setDraft(value); setError(''); }
        if (e.key === 'Enter' && !e.isComposing && (prop !== 'text' || e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          e.currentTarget.blur();
        }
      }} />
    {error && <small role="alert">{error}</small>}
  </label>;
}

export function ContentFields({ node }: { node: Node }) {
  return <>
    {(node.kind === 'text' || node.kind === 'heading' || node.kind === 'link') &&
      <EditField id={node.id} label="Text" prop="text" value={node.props.text} />}
    {node.kind === 'button' && <EditField id={node.id} label="Button label" prop="label" value={node.props.label} />}
    {(node.kind === 'link' || node.kind === 'button') &&
      <EditField id={node.id} label="Destination" prop="href" value={node.props.href} />}
    {node.kind === 'image' && <EditField id={node.id} label="Alt text" prop="alt" value={node.props.alt} />}
  </>;
}
