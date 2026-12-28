import { useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { useUnsaved } from '../ui/unsaved';
import { front as words } from './frontWords';

const DOCS = 'https://docs.gessocms.com/build/preview/';

/** Where a front end of the site's own shows drafts. */
export function FrontPreview({ siteId, mayChange }: { siteId: string; mayChange: boolean }) {
  const path = `/sites/${encodeURIComponent(siteId)}/preview-address`;
  const stored = useLoaded((signal) => request<{ address: string | null }>(path, { signal }), [path]);
  const { value } = stored;
  if (value && !value.address && !mayChange) return null;
  return <section class="settings-section">
    <h2>{words.title}</h2>
    <p>{words.intro} <a href={DOCS} target="_blank" rel="noopener noreferrer">{words.docs}</a></p>
    {stored.error ? <LoadError retry={stored.reload}>{words.failed}</LoadError>
      : !value ? <Skeleton label={words.loading} lines={2} />
        : mayChange ? <Form path={path} was={value.address ?? ''} saved={(address) => stored.set({ address })} />
          : <p><code>{value.address}</code></p>}
  </section>;
}

function Form({ path, was, saved }: { path: string; was: string; saved: (address: string | null) => void }) {
  const [address, setAddress] = useState(was);
  const [busy, wait] = useState(false);
  const [note, tell] = useState('');
  const errors = useFieldErrors();
  const changed = address.trim() !== was;
  useUnsaved(changed);
  async function submit(event: Event) {
    event.preventDefault();
    if (busy || !changed) return;
    wait(true);
    tell('');
    errors.clear();
    try {
      const next = await request<{ address: string | null }>(path, { method: 'PUT', body: { address: address.trim() || null } });
      setAddress(next.address ?? '');
      saved(next.address);
      tell(next.address ? words.saved : words.gone);
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  return <form class="settings-card" onSubmit={submit}>
    <label>{words.address}
      <Input class="plain" type="url" inputMode="url" autoComplete="off" spellcheck={false} maxLength={500} value={address} disabled={busy}
        placeholder="https://www.example.com/preview"
        onInput={(e) => { tell(''); errors.clear(); setAddress(e.currentTarget.value); }} {...errors.at('address', 'front-hint')} />
      {errors.note('address')}
      <small id="front-hint">{words.hint}</small>
    </label>
    {errors.rest()}
    <div class="settings-actions">
      <Button type="submit" aria-disabled={busy || !changed || undefined}>{busy ? words.saving : words.save}</Button>
      <span role="status">{note}</span>
    </div>
  </form>;
}
