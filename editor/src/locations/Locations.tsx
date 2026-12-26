import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { again, brand, type Brand, type Overview } from './api';
import { Home } from './Home';
import { Office } from './Office';
import './locations.css';
import { t } from '../words';

/** One brand with many websites. What it shows depends on the side: head office, a location, or neither yet. */
export function Locations({ siteId }: { siteId: string }) {
  const api = brand(siteId);
  const { value, error, reload } = useLoaded((signal) => api.get<Overview>('', signal), [siteId]);
  if (error && !value) return <Screen><LoadError retry={reload}>{error}</LoadError></Screen>;
  if (!value) return <Screen><Skeleton rows label={t('locations.Locations.loading_locations')} /></Screen>;
  if (!value.on) return <Screen><Empty title={t('locations.Locations.brand_network_is_off')}>{t('locations.Locations.turn_it_on_under_settings')}</Empty></Screen>;
  if (value.home) return <Home api={api} home={value.home} manages={value.manages} reload={reload} />;
  if (value.office) return <Office api={api} office={value.office} reload={reload} />;
  return value.manages ? <Start api={api} done={again} /> : <Screen about={t('locations.Locations.nobody_has_said_yet_whether')} />;
}

function Start({ api, done }: { api: Brand; done: () => void }) {
  const [side, setSide] = useState<'office' | 'home'>('office');
  const [name, setName] = useState('');
  const [invitation, setInvitation] = useState('');
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  async function submit(event: Event) {
    event.preventDefault();
    setBusy(true);
    errors.clear();
    try {
      if (side === 'office') await api.put('/office', { name: name.trim(), ownUpdates: true, keys: ['city', 'street', 'phone', 'email', 'hours'] });
      else await api.post('/home', { invitation: invitation.trim() });
      done();
    } catch (cause) {
      errors.fail(cause);
      setBusy(false);
    }
  }
  return <Screen class="settings-screen" form about={t('locations.Locations.one_head_office_and_a')}>
    <form class="settings-card" onSubmit={submit}>
      <fieldset class="settings-events brand-sides">
        <legend>{t('locations.Locations.this_website_is')}</legend>
        <label><input type="radio" name="side" checked={side === 'office'} disabled={busy} onChange={() => setSide('office')} /> {t('locations.Locations.head_office')}</label>
        <label><input type="radio" name="side" checked={side === 'home'} disabled={busy} onChange={() => setSide('home')} /> {t('locations.Locations.a_location')}</label>
      </fieldset>
      {side === 'office' ? <label>{t('locations.Locations.name_of_the_brand')}
        <Input required maxLength={100} value={name} disabled={busy} onInput={(e) => { errors.clear(); setName(e.currentTarget.value); }} {...errors.at('name')} />
        {errors.note('name')}
      </label> : <label>{t('locations.Locations.invitation_from_head_office')}
        <textarea class="g-input" required rows={4} spellcheck={false} value={invitation} disabled={busy} onInput={(e) => { errors.clear(); setInvitation(e.currentTarget.value); }} {...errors.at('invitation')} />
        {errors.note('invitation')}
        <small>{t('locations.Locations.head_office_makes_one_for')}</small>
      </label>}
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={busy}>{side === 'office' ? t('locations.Locations.make_this_head_office') : t('locations.Locations.connect')}</Button>
        {errors.rest()}
      </div>
    </form>
  </Screen>;
}
