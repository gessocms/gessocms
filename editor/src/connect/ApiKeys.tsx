import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { readable, shortDay } from '../ui/time';
import { differs, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { SCOPES, words } from './apiKeysWords';
import { Copyable } from './Copyable';
import { FrontPreview } from './FrontPreview';
import { canHave, kept, suggested, toggled, type ApiKey, type ApiKeyList, type Scope } from './scopes';
import { keys as times } from './words';
import './connect.css';

const DOCS = 'https://docs.gessocms.com/build/write-api/';

function NewKey({ data, made, close }: { data: ApiKeyList; made: (key: string) => void; close: () => void }) {
  const initial = { name: '', scopes: suggested(data.scopes), collections: null as string[] | null, days: 90 as number | null };
  const [value, setValue] = useState(initial);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(differs(value, initial));
  const change = (next: Partial<typeof value>) => {
    errors.clear();
    setValue({ ...value, ...next });
  };
  const some = value.collections !== null;
  const reach = (collections: string[] | null) => change({ collections, scopes: kept(value.scopes, data.scopes, collections !== null) });
  async function submit(event: Event) {
    event.preventDefault();
    wait(true);
    errors.clear();
    try {
      made((await request<{ key: string }>('/api-keys', { method: 'POST', body: value })).key);
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }
  return <form class="settings-card" onSubmit={submit}>
    <label>{words.name}
      <Input class="plain" required maxLength={60} value={value.name} placeholder={words.namePlaceholder} disabled={busy}
        onInput={(e) => change({ name: e.currentTarget.value })} {...errors.at('name')} />
      {errors.note('name')}
    </label>
    {data.collections.length > 0 && <fieldset class="connect-levels api-where" disabled={busy}>
      <legend>{words.where}</legend>
      <label><input type="radio" name="reach" checked={!some} onChange={() => reach(null)} /><span>{words.everything}</span></label>
      <label><input type="radio" name="reach" checked={some} onChange={() => reach([])} /><span>{words.some}</span></label>
      {some && <div class="api-collections" role="group" aria-label={words.some}>
        {data.collections.map(({ id, name }) => <label key={id}>
          <input type="checkbox" checked={value.collections!.includes(id)} onChange={() => reach(toggled(value.collections!, id))} /><span>{name}</span>
        </label>)}
      </div>}
      {errors.note('collections')}
    </fieldset>}
    <fieldset class="connect-levels api-scopes" disabled={busy}>
      <legend>{words.may}</legend>
      {data.scopes.map((offer) => <label key={offer.scope}>
        <input type="checkbox" checked={value.scopes.includes(offer.scope)} disabled={!canHave(offer, some)}
          onChange={() => change({ scopes: toggled(value.scopes, offer.scope) })} />
        <span>
          <strong>{SCOPES[offer.scope].name}</strong> <code>{offer.scope}</code>
          <small>{!offer.allowed ? words.notYours : canHave(offer, some) ? SCOPES[offer.scope].detail : words.whole}</small>
        </span>
      </label>)}
      {errors.note('scopes')}
    </fieldset>
    <label>{words.ends}
      <Select value={value.days ?? ''} disabled={busy} {...errors.at('days', value.days ? undefined : 'never-hint')}
        onChange={(e) => change({ days: Number(e.currentTarget.value) || null })}>
        {Object.entries(times.days).map(([days, label]) => <option key={days} value={days}>{label}</option>)}
        <option value="">{times.never}</option>
      </Select>
      {errors.note('days')}
      {!value.days && <small id="never-hint">{times.neverHint}</small>}
    </label>
    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !value.name.trim() || !value.scopes.length || value.collections?.length === 0}>
        {busy ? words.creating : words.create}
      </Button>
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>{words.cancel}</Button>
      {errors.rest()}
    </div>
  </form>;
}

const names = (scopes: Scope[]): string => scopes.map((scope) => SCOPES[scope]?.name ?? scope).join(', ');

function until({ endsAt }: ApiKey): string {
  if (!endsAt) return words.noEnd;
  return endsAt > Date.now() ? words.endsOn(shortDay(endsAt)) : words.ended(shortDay(endsAt));
}

function List({ keys, gone }: { keys: ApiKey[]; gone: (one: ApiKey) => void }) {
  const [asked, ask] = useState<ApiKey>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const close = () => { fail(''); ask(undefined); };
  async function end(one: ApiKey) {
    wait(true);
    fail('');
    try {
      await request('/connect/' + encodeURIComponent(one.id), { method: 'DELETE' });
      ask(undefined);
      gone(one);
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return <>
    {asked && <Dialog title={words.deleteOne(asked.name)} onDismiss={close}>
      <p>{words.deleteText(asked.name)}</p>
      {error && <Problem>{error}</Problem>}
      <div class="confirm-actions">
        <Button onClick={close}>{words.cancel}</Button>
        <Button variant="danger" disabled={busy} onClick={() => void end(asked)}>{words.delete}</Button>
      </div>
    </Dialog>}
    {!keys.length ? <p>{words.none}</p> : <ul class="connect-list">
      {keys.map((one) => <li key={one.id}>
        <div><strong>{one.name}</strong><small>{until(one)}</small>
          {one.stopped && <small class="connect-stopped">{words.stopped}</small>}</div>
        <dl class="api-key">
          <div><dt>{words.person}</dt><dd>{one.mine ? words.you : one.person}</dd></div>
          <div><dt>{words.may}</dt><dd>{names(one.scopes.filter((scope) => !one.without.includes(scope)))}
            {one.without.length > 0 && <small>{words.without(names(one.without))}</small>}</dd></div>
          <div><dt>{words.where}</dt><dd>{one.collections ? one.collections.join(', ') : words.everything}</dd></div>
          <div><dt>{words.used}</dt><dd>{one.lastUsedAt
            ? <time dateTime={new Date(one.lastUsedAt).toISOString()} title={readable(one.lastUsedAt)}>{shortDay(one.lastUsedAt)}</time>
            : words.unused}</dd></div>
        </dl>
        <Button aria-label={words.deleteOne(one.name)} onClick={() => ask(one)}>{words.delete}</Button>
      </li>)}
    </ul>}
  </>;
}

export function ApiKeys({ siteId, settings }: { siteId: string; settings: boolean }) {
  const [data, setData] = useState<ApiKeyList>();
  const [failed, fail] = useState(false);
  const [notice, tell] = useState('');
  const [open, setOpen] = useState(false);
  const [key, setKey] = useState('');
  const [taken, take] = useState(false);
  useUnsaved(!!key && !taken, SHOWN_ONCE);
  async function load() {
    fail(false);
    try {
      setData(await request<ApiKeyList>('/api-keys'));
    } catch {
      fail(true);
    }
  }
  useEffect(() => { void load(); }, []);
  const lost = failed && <LoadError retry={() => void load()}>{words.failed}</LoadError>;
  if (!data) return <Screen>{lost || <Skeleton label={words.loading} lines={5} />}</Screen>;
  return <Screen class="settings-screen connect" about={<>{words.intro} <a href={DOCS} target="_blank" rel="noopener noreferrer">{words.docs}</a></>}>
    {key ? <aside class="settings-secret">
      <h2>{words.shown}</h2>
      <p>{words.once}</p>
      <Copyable label={words.label} value={key} copied={() => take(true)} />
      <div class="settings-actions"><Button onClick={() => { setKey(''); take(false); }}>{words.saved}</Button></div>
    </aside>
      : open ? <NewKey data={data} close={() => setOpen(false)} made={(next) => { setKey(next); setOpen(false); void load(); }} />
      : <div><Button variant={data.keys.length ? undefined : 'primary'} onClick={() => { tell(''); setOpen(true); }}>{words.make}</Button></div>}
    <p role="status" class="connect-notice">{notice}</p>
    {lost}
    <section class="settings-section">
      <h2>{words.keys}</h2>
      <List keys={data.keys} gone={(one) => {
        setData({ ...data, keys: data.keys.filter(({ id }) => id !== one.id) });
        tell(words.deleted(one.name));
      }} />
    </section>
    <section class="settings-section">
      <h2>{words.address}</h2>
      <Copyable label={words.address} value={data.address} />
    </section>
    <FrontPreview siteId={siteId} mayChange={settings} />
  </Screen>;
}
