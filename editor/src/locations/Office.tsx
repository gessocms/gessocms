import { useState } from 'preact/hooks';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { TabList } from '../ui/kit';
import { stay, useSearch } from '../ui/route';
import { Screen } from '../ui/Screen';
import { differs, useUnsaved } from '../ui/unsaved';
import { type Brand, type Office as State } from './api';
import { Changes } from './Changes';
import { Requests } from './Requests';
import { Send } from './Send';
import { Services } from './Services';
import { SharedList } from './Shared';
import { LocationTable } from './Table';
import { t } from '../words';

const PARTS = [
  { id: 'locations', label: t('locations.Office.locations') },
  { id: 'shared', label: t('locations.Office.shared') },
  { id: 'services', label: t('locations.Office.services') },
  { id: 'changes', label: t('locations.Office.changes') },
  { id: 'requests', label: t('locations.Office.requests') },
] as const;
type Part = (typeof PARTS)[number]['id'];

const partUrl = (part: string) => `?tab=Locations&part=${part}`;

/** The one screen of head office. */
export function Office({ api, office, reload }: { api: Brand; office: State; reload: () => void }) {
  const asked = new URLSearchParams(useSearch()).get('part');
  const part: Part = PARTS.find(({ id }) => id === asked)?.id ?? 'locations';
  const [sending, setSending] = useState(false);
  const [settings, setSettings] = useState(false);
  const open = (next: string) => stay(partUrl(next));
  if (sending) return <Send api={api} back={() => setSending(false)} sent={() => { setSending(false); open('changes'); }} />;
  const tabs = PARTS.map(({ id, label }) => ({ id, label: id === 'requests' && office.requests ? `${label} (${office.requests})` : label }));
  return <Screen class="brand" about={t('locations.Office.head_office_of', { name: office.name })} actions={<>
    <Button onClick={() => setSettings(true)}>{t('locations.Office.settings')}</Button>
    <Button variant="primary" onClick={() => setSending(true)}>{t('locations.Office.send_a_change')}</Button>
  </>}>
    {settings && <OfficeSettings api={api} office={office} close={() => setSettings(false)} saved={() => { setSettings(false); reload(); }} />}
    <TabList label={t('locations.Office.parts_of_head_office')} tabs={tabs} open={part} onOpen={open}>
      {part === 'locations' && <LocationTable api={api} />}
      {part === 'shared' && <SharedList api={api} send={() => setSending(true)} />}
      {part === 'services' && <Services api={api} />}
      {part === 'changes' && <Changes api={api} />}
      {part === 'requests' && <Requests api={api} changed={reload} />}
    </TabList>
  </Screen>;
}

function OfficeSettings({ api, office, close, saved }: { api: Brand; office: State; close: () => void; saved: () => void }) {
  const [start] = useState({ name: office.name, ownUpdates: office.ownUpdates, keys: office.keys.filter((key) => key !== 'name').join(', ') });
  const [draft, setDraft] = useState(start);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, start));
  const set = (more: Partial<typeof start>) => { errors.clear(); setDraft({ ...draft, ...more }); };
  const dismiss = () => { if (mayClose()) close(); };
  return <Dialog title={t('locations.Office.head_office')} class="brand-form" onDismiss={dismiss}>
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
      <label>{t('locations.Office.name_of_the_brand')}
        <Input required maxLength={100} value={draft.name} onInput={(e) => set({ name: e.currentTarget.value })} {...errors.at('name')} />
        {errors.note('name')}
      </label>
      <label>{t('locations.Office.values_that_each_location_fills')}
        <Input value={draft.keys} spellcheck={false} onInput={(e) => set({ keys: e.currentTarget.value })} {...errors.at('keys', 'keys-help')} />
        {errors.note('keys')}
        <small id="keys-help">{t('locations.Office.write_or_in_a_text')}</small>
      </label>
      <label class="check">
        <input type="checkbox" checked={draft.ownUpdates} onChange={(e) => set({ ownUpdates: e.currentTarget.checked })} />
        <span>{t('locations.Office.changes_go_online_at_the')}<small>{t('locations.Office.otherwise_somebody_at_each_location')}</small></span>
      </label>
      <div class="confirm-actions">
        <Button disabled={busy} onClick={dismiss}>{t('locations.Office.cancel')}</Button>
        <Button variant="primary" type="submit" disabled={busy}>{t('locations.Office.save')}</Button>
        {errors.rest()}
      </div>
    </form>
  </Dialog>;
}
