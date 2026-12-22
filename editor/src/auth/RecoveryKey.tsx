import { useState } from 'preact/hooks';

/** The single-use key, whole: it is shown this one time. */
export function RecoveryKey({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState('');
  return <>
    <textarea class="recovery-key" aria-label="New recovery key" rows={3} readOnly spellcheck={false} value={value}
      onFocus={e => e.currentTarget.select()} />
    <button type="button" onClick={async () => {
      try {
        await navigator.clipboard.writeText(value);
        setCopied(true);
        setError('');
      } catch { setError('Select and copy the key manually.'); }
    }}>{copied ? 'Copied' : 'Copy recovery key'}</button>
    {error && <p role="alert">{error}</p>}
  </>;
}
