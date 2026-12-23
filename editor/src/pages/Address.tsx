import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { addressDoubt, saveSite, type Site } from './liveApi';

/** Asks for the public address where it is about to matter. */
export function AddressPrompt({ siteId, owner, saved, suggested = '', note }: {
  siteId?: string;
  owner: boolean;
  saved: (site: Site) => void;
  /** An address that is likely the right one. */
  suggested?: string;
  note?: string;
}) {
  const [url, setUrl] = useState(suggested);
  const [busy, wait] = useState(false);
  const [doubted, doubt] = useState('');
  const errors = useFieldErrors();
  useUnsaved(url.trim() !== suggested);
  async function submit(e: Event) {
    e.preventDefault();
    if (!siteId || busy) return;
    const question = url !== doubted && addressDoubt(url);
    if (question) {
      doubt(url);
      errors.fail(fieldProblem('publicUrl', question));
      return;
    }
    wait(true);
    errors.clear();
    try {
      const next = await saveSite(siteId, { publicUrl: url });
      if (next) saved(next);
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  }
  return <form class="address-prompt" onSubmit={submit}>
    <strong>Where will visitors find this site?</strong>
    <p>Search engines and shared links need its public address. {owner
      ? 'Until you add it, Gesso leaves it out of your pages.'
      : 'Ask an owner to add it in Settings.'} {owner && note}</p>
    {owner && <div>
      <Input required aria-label="Public address" placeholder="https://www.example.com" autocomplete="url" inputMode="url"
        value={url} disabled={busy} onInput={e => setUrl(e.currentTarget.value)} {...errors.at('publicUrl')} />
      <Button type="submit" disabled={busy || !url.trim()}>{busy ? 'Saving…' : 'Save address'}</Button>
    </div>}
    {errors.note('publicUrl')}{errors.rest()}
  </form>;
}
