import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { saveSite, type Site } from './liveApi';

/** Asks for the public address where it is about to matter. */
export function AddressPrompt({ siteId, owner, saved }: { siteId?: string; owner: boolean; saved: (site: Site) => void }) {
  const [url, setUrl] = useState('');
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  async function submit(e: Event) {
    e.preventDefault();
    if (!siteId || busy) return;
    wait(true);
    fail('');
    try {
      const next = await saveSite(siteId, { publicUrl: url });
      if (next) saved(next);
      else wait(false);
    } catch (cause) {
      fail((cause as Error).message);
      wait(false);
    }
  }
  return <form class="address-prompt" onSubmit={submit}>
    <strong>Where will visitors find this site?</strong>
    <p>Search engines and shared links need its public address. {owner
      ? 'Until you add it, Gesso leaves it out of your pages.'
      : 'Ask an owner to add it in Settings.'}</p>
    {owner && <div>
      <Input required aria-label="Public address" placeholder="https://www.example.com" autocomplete="url" inputMode="url"
        value={url} disabled={busy} onInput={e => setUrl(e.currentTarget.value)} />
      <Button type="submit" disabled={busy || !url.trim()}>{busy ? 'Saving…' : 'Save address'}</Button>
    </div>}
    {error && <p role="alert">{error}</p>}
  </form>;
}
