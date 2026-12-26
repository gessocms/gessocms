import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { startOver, brand, type Brand as Api, type Overview } from './api';
import { Home } from './Home';
import { Office } from './Office';
import '../locations/locations.css';
import './brand.css';
import { t } from '../words';

export interface Shown {
  /** The part of the screen with all locations that is open, as its address says. */
  view?: string;
  /** Under the same part about locations with a page in this website. */
  below?: boolean;
  /** What stands above the list of locations. */
  children?: ComponentChildren;
}

/** One brand with many websites. What it shows depends on the side: head office, a location, or neither yet. */
export function Brand({ siteId, ...shown }: { siteId: string } & Shown) {
  const api = brand(siteId);
  const { value, error, reload } = useLoaded((signal) => api.get<Overview>('', signal), [siteId]);
  const around = (inside: ComponentChildren, about?: string) => (shown.below ? <section class="brand brand-below"><h2 class="loc-title">{t('brand.Office.own_websites')}</h2>{about && <p>{about}</p>}{inside}</section>
    : <Screen class="settings-screen" form about={about}>{shown.children}{inside}</Screen>);
  if (error && !value) return around(<LoadError retry={reload}>{error}</LoadError>);
  if (!value) return around(<Skeleton rows label={t('brand.Brand.loading')} />);
  if (value.home) return <Home api={api} home={value.home} manages={value.manages} reload={reload} />;
  if (value.office) return <Office api={api} office={value.office} reload={reload} {...shown} />;
  if (shown.below && shown.view) return null;
  if (!value.on || !value.manages) return around(null, value.on ? t('brand.Brand.nobody_has_said_yet_whether') : t('brand.Brand.turn_it_on_under_settings'));
  return around(<Start api={api} />, t('brand.Brand.one_head_office_and_a'));
}

function Start({ api }: { api: Api }) {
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
      startOver(side === 'office' ? 'Locations' : 'Head office');
    } catch (cause) {
      errors.fail(cause);
      setBusy(false);
    }
  }
  return <form class="settings-card" onSubmit={submit}>
    <fieldset class="settings-events brand-sides">
      <legend>{t('brand.Brand.this_website_is')}</legend>
      <label><input type="radio" name="side" checked={side === 'office'} disabled={busy} onChange={() => setSide('office')} /> {t('brand.Brand.head_office')}</label>
      <label><input type="radio" name="side" checked={side === 'home'} disabled={busy} onChange={() => setSide('home')} /> {t('brand.Brand.a_location')}</label>
    </fieldset>
    {side === 'office' ? <label>{t('brand.Brand.name_of_the_brand')}
      <Input required maxLength={100} value={name} disabled={busy} onInput={(e) => { errors.clear(); setName(e.currentTarget.value); }} {...errors.at('name')} />
      {errors.note('name')}
    </label> : <label>{t('brand.Brand.invitation_from_head_office')}
      <textarea class="g-input" required rows={4} spellcheck={false} value={invitation} disabled={busy} onInput={(e) => { errors.clear(); setInvitation(e.currentTarget.value); }} {...errors.at('invitation')} />
      {errors.note('invitation')}
      <small>{t('brand.Brand.head_office_makes_one_for')}</small>
    </label>}
    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy}>{side === 'office' ? t('brand.Brand.make_this_head_office') : t('brand.Brand.connect')}</Button>
      {errors.rest()}
    </div>
  </form>;
}
