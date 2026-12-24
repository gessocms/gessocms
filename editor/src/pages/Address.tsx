import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { addressDoubt, saveSite, type Site } from './liveApi';
import { t } from '../words';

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
    <strong>{t('pages.Address.where_will_visitors_find_this')}</strong>
    <p>{t('pages.Address.search_engines_and_shared_links')} {owner
      ? t('pages.Address.until_you_add_it_gesso')
      : t('pages.Address.ask_an_owner_to_add')} {owner && note}</p>
    {owner && <div>
      <Input required aria-label={t('pages.Address.public_address')} placeholder="https://www.example.com" autocomplete="url" inputMode="url"
        value={url} disabled={busy} onInput={e => setUrl(e.currentTarget.value)} {...errors.at('publicUrl')} />
      <Button type="submit" disabled={busy || !url.trim()}>{busy ? t('pages.Address.saving') : t('pages.Address.save_address')}</Button>
    </div>}
    {errors.note('publicUrl')}{errors.rest()}
  </form>;
}
