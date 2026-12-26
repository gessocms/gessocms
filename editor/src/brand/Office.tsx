import { useState } from 'preact/hooks';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { deskChanged } from '../pages/deskChanged';
import { viewUrl } from '../pages/views';
import { go } from '../ui/route';
import { Screen } from '../ui/Screen';
import { differs, useUnsaved } from '../ui/unsaved';
import type { Brand, Office as State } from './api';
import type { Shown } from './Brand';
import { Changes } from './Changes';
import { Requests } from './Requests';
import { Send } from './Send';
import { Services } from './Services';
import { SharedList } from './Shared';
import { LocationTable } from './Table';
import { t } from '../words';

/** Head office of a brand, in the parts of the screen with all locations. */
export function Office({ api, office, reload, view = '', below, children }: { api: Brand; office: State; reload: () => void } & Shown) {
  const [settings, setSettings] = useState(false);
  const send = () => go(viewUrl('send'));
  if (view === 'send') return <Send api={api} back={() => go(viewUrl(''))} sent={() => go(viewUrl('changes'))} />;
  // The menu says how many questions wait.
  const changed = () => { reload(); deskChanged(); };
  const actions = <>
    {!view && <Button onClick={() => setSettings(true)}>{t('brand.Office.settings')}</Button>}
    <Button variant={below ? 'secondary' : 'primary'} onClick={send}>{t('brand.Office.send_a_change')}</Button>
  </>;
  const part = <>
    {settings && <OfficeSettings api={api} office={office} close={() => setSettings(false)} saved={() => { setSettings(false); reload(); }} />}
    {!view && <LocationTable api={api} />}
    {view === 'changes' && <Changes api={api} />}
    {view === 'services' && <><Requests api={api} about="services" changed={changed} /><Services api={api} /></>}
    {view === 'added' && <Requests api={api} about="added" changed={changed} />}
    {view === 'shared' && <SharedList api={api} send={send} />}
  </>;
  if (below) return <section class="brand brand-below"><div class="loc-head"><h2 class="loc-title">{t('brand.Office.own_websites')}</h2><div class="settings-actions">{actions}</div></div>{part}</section>;
  return <Screen class="brand" about={!view && t('brand.Office.head_office_of', { name: office.name })} actions={actions}>{!view && children}{part}</Screen>;
}

function OfficeSettings({ api, office, close, saved }: { api: Brand; office: State; close: () => void; saved: () => void }) {
  const [start] = useState({ name: office.name, ownUpdates: office.ownUpdates, keys: office.keys.filter((key) => key !== 'name').join(', ') });
  const [draft, setDraft] = useState(start);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, start));
  const set = (more: Partial<typeof start>) => { errors.clear(); setDraft({ ...draft, ...more }); };
  const dismiss = () => { if (mayClose()) close(); };
  return <Dialog title={t('brand.Office.head_office')} class="brand-form" onDismiss={dismiss}>
    <form onSubmit={async (event) => {
      event.preventDefault();
      setBusy(true);
      try {
        await api.put('/office', { name: draft.name.trim(), ownUpdates: draft.ownUpdates, keys: draft.keys.split(/[\s,;{}]+/).filter(Boolean) });
        done();
        saved();
      } catch (cause) {
        errors.fail(cause);
        setBusy(false);
      }
    }}>
      <label>{t('brand.Office.name_of_the_brand')}
        <Input required maxLength={100} value={draft.name} onInput={(e) => set({ name: e.currentTarget.value })} {...errors.at('name')} />
        {errors.note('name')}
      </label>
      <label>{t('brand.Office.values_that_each_location_fills')}
        <Input value={draft.keys} spellcheck={false} onInput={(e) => set({ keys: e.currentTarget.value })} {...errors.at('keys', 'keys-help')} />
        {errors.note('keys')}
        <small id="keys-help">{t('brand.Office.write_or_in_a_text')}</small>
      </label>
      <label class="check">
        <input type="checkbox" checked={draft.ownUpdates} onChange={(e) => set({ ownUpdates: e.currentTarget.checked })} />
        <span>{t('brand.Office.changes_go_online_at_the')}<small>{t('brand.Office.otherwise_somebody_at_each_location')}</small></span>
      </label>
      <div class="confirm-actions">
        <Button disabled={busy} onClick={dismiss}>{t('brand.Office.cancel')}</Button>
        <Button variant="primary" type="submit" disabled={busy}>{t('brand.Office.save')}</Button>
        {errors.rest()}
      </div>
    </form>
  </Dialog>;
}
