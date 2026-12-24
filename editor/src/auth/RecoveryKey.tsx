import { useState } from 'preact/hooks';
import { Problem } from '../ui/loaded';
import { t } from '../words';

/** The single-use key, whole: it is shown this one time. */
export function RecoveryKey({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState('');
  return <>
    <textarea class="recovery-key" aria-label={t('auth.RecoveryKey.new_recovery_key')} rows={3} readOnly spellcheck={false} value={value}
      onFocus={e => e.currentTarget.select()} />
    <button type="button" onClick={async () => {
      try {
        await navigator.clipboard.writeText(value);
        setCopied(true);
        setError('');
      } catch { setError(t('auth.RecoveryKey.select_and_copy_the_key')); }
    }}>{copied ? t('auth.RecoveryKey.copied') : t('auth.RecoveryKey.copy_recovery_key')}</button>
    {error && <Problem>{error}</Problem>}
  </>;
}
