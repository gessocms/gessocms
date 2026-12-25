import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { screen } from './words';

/** A text to take somewhere else, with its button. */
export function Copyable({ label, value, copied, prose }: { label: string; value: string; copied?: () => void; prose?: boolean }) {
  const [said, say] = useState('');
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      say(screen.copied);
      copied?.();
    } catch {
      say(screen.copyByHand);
    }
  }
  return <div class={prose ? 'connect-copy connect-prose' : 'connect-copy'}>
    <Input readOnly aria-label={label} value={value} onFocus={(e) => e.currentTarget.select()} onCopy={copied} />
    <Button aria-label={`${screen.copy}: ${label}`} onClick={() => void copy()}>{screen.copy}</Button>
    <span role="status">{said}</span>
  </div>;
}
