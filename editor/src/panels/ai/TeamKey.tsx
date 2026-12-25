import { useEffect, useState } from 'preact/hooks';
import { request } from '../../api/request';
import { INVITE_ROLES, roleLabel } from '../../auth/roles';
import { Button, Dialog, Input, Select } from '../../ui/controls';
import './teamKey.css';
import { useFieldErrors } from '../../ui/fieldErrors';
import { Field, Skeleton } from '../../ui/kit';
import { LoadError, Problem, startAgain, useLoaded } from '../../ui/loaded';
import { messageOf } from '../../api/message';
import { differs, useUnsaved } from '../../ui/unsaved';
import { t } from '../../words';
import { CUSTOM_MODEL, isPreset, modelOk, providerLabel, providerOf, type ProviderInfo } from './models';

interface Stored {
  provider: string; model: string; base_url: string | null; has_key: boolean; hint: string;
  on: boolean; roles: string[]; each: number; all: number;
}
interface Status {
  team: Stored | null;
  roles: { id: string; name?: string }[];
  used: { id: string; name: string | null; asked: number; read: number; written: number }[];
  providers: ProviderInfo[];
  allow_local_ai: boolean;
}

const PATH = '/ai/team';
const NEW = { provider: 'openai', key: '', model: '', base_url: '', on: false, roles: ['editor'], each: 100, all: 1000 };

function KeyForm({ status, saved, cancel }: { status: Status; saved: (now: Status, said: string) => void; cancel?: () => void }) {
  const { team, providers } = status;
  const [start] = useState(() => (team
    ? { ...NEW, provider: team.provider, model: team.model, base_url: team.base_url ?? '', on: team.on, roles: team.roles, each: team.each, all: team.all }
    : { ...NEW, model: providerOf(providers, NEW.provider)?.default_model ?? '' }));
  const [draft, setDraft] = useState(start);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, start));
  const set = (more: Partial<typeof start>) => { setDraft({ ...draft, ...more }); errors.clear(); setNotice(''); };
  const models = providerOf(providers, draft.provider)?.models ?? [];
  const other = !isPreset(providers, draft.provider, draft.model);
  const custom = draft.provider === 'custom';
  const kept = !!team?.has_key && team.provider === draft.provider && (team.base_url ?? '') === (custom ? draft.base_url.trim() : '');
  const ready = modelOk(draft.provider, draft.model) && (custom || kept || draft.key.trim().length >= 8);
  const what = () => ({ provider: draft.provider, model: draft.model, key: draft.key.trim(), ...(custom && { base_url: draft.base_url.trim() }) });

  const run = async (act: () => Promise<void>) => {
    setBusy(true);
    setNotice('');
    errors.clear();
    try { await act(); } catch (e) { errors.fail(e); } finally { setBusy(false); }
  };
  const number = (field: 'each' | 'all', label: string, help: string) => <Field label={label} help={help}>{(about) =>
    <Input {...about} type="number" inputMode="numeric" min={1} max={1000000} required value={String(draft[field])} disabled={busy}
      onInput={(e) => set({ [field]: Math.trunc(Number(e.currentTarget.value)) })} />}</Field>;

  return <form class="team-key" onSubmit={(e) => {
    e.preventDefault();
    void run(async () => {
      const now = await request<Status>(PATH, { method: 'PUT', body: { ...what(), on: draft.on, roles: draft.roles, each: draft.each, all: draft.all } });
      done();
      saved(now, t('panels.ai.TeamKey.saved'));
    });
  }}>
    <Field label={t('panels.ai.AiPanel.provider')}>{(about) => <Select {...about} value={draft.provider} disabled={busy}
      onChange={(e) => set({ provider: e.currentTarget.value, model: providerOf(providers, e.currentTarget.value)?.default_model ?? '' })}>
      {providers.map((p) => <option key={p.id} value={p.id}>{p.label}</option>)}
    </Select>}</Field>
    {custom && <Field label={t('panels.ai.AiPanel.base_url')}>{(about) => <Input {...about} type="url" autoComplete="off" spellcheck={false} value={draft.base_url} disabled={busy}
      onInput={(e) => set({ base_url: e.currentTarget.value })} {...errors.at('base_url')} />}</Field>}
    {errors.note('base_url')}
    {models.length > 0 && <Field label={t('panels.ai.TeamKey.model')}>{(about) => <Select {...about} value={other ? CUSTOM_MODEL : draft.model} disabled={busy}
      onChange={(e) => set({ model: e.currentTarget.value === CUSTOM_MODEL ? '' : e.currentTarget.value })}>
      {models.map((m) => <option key={m.id} value={m.id}>{m.label}</option>)}
      <option value={CUSTOM_MODEL}>{t('panels.ai.AiPanel.custom_model_id')}</option>
    </Select>}</Field>}
    {(other || !models.length) && <Input aria-label={t('panels.ai.AiPanel.model_id')} autoComplete="off" spellcheck={false} value={draft.model} disabled={busy}
      onInput={(e) => set({ model: e.currentTarget.value })} {...errors.at('model')} />}
    {errors.note('model')}
    <Field label={t('panels.ai.AiPanel.api_key')} help={kept ? t('panels.ai.TeamKey.stays') : t('panels.ai.TeamKey.nobody_reads')}>{(about) =>
      <Input {...about} type="password" autoComplete="off" spellcheck={false} value={draft.key} disabled={busy}
        onInput={(e) => set({ key: e.currentTarget.value })} {...errors.at('key', about['aria-describedby'])} />}</Field>
    {errors.note('key')}
    <label class="access-choice"><input type="checkbox" checked={draft.on} disabled={busy} onChange={(e) => set({ on: e.currentTarget.checked })} /> {t('panels.ai.TeamKey.share')}</label>
    <fieldset disabled={busy}>
      <legend>{t('panels.ai.TeamKey.who')}</legend>
      {status.roles.map(({ id, name }) => <label class="access-choice" key={id}>
        <input type="checkbox" checked={draft.roles.includes(id)} onChange={(e) =>
          set({ roles: e.currentTarget.checked ? [...draft.roles, id] : draft.roles.filter((one) => one !== id) })} /> {name ?? roleLabel(id)}
      </label>)}
      {errors.note('roles')}
    </fieldset>
    {number('each', t('panels.ai.TeamKey.each'), t('panels.ai.TeamKey.each_help'))}
    {number('all', t('panels.ai.TeamKey.all'), t('panels.ai.TeamKey.all_help'))}
    {errors.note('limits')}
    {errors.rest()}
    {notice && <p class="ai-note" role="status">{notice}</p>}
    <div class="ai-setup-actions">
      <Button disabled={busy || !ready} onClick={() => void run(async () => {
        await request(PATH + '/test', { method: 'POST', body: what() });
        setNotice(t('panels.ai.AiPanel.connection_succeeded'));
      })}>{t('panels.ai.AiPanel.test_connection')}</Button>
      {cancel && <Button disabled={busy} onClick={() => { if (mayClose()) cancel(); }}>{t('panels.ai.TeamKey.cancel')}</Button>}
      <Button type="submit" variant="primary" disabled={busy || !ready}>{t('panels.ai.TeamKey.save')}</Button>
    </div>
  </form>;
}

const names = (status: Status, ids: string[]) =>
  ids.map((id) => status.roles.find((role) => role.id === id)?.name ?? (INVITE_ROLES.some(({ role }) => role === id) || id === 'owner' ? roleLabel(id) : '')).filter(Boolean).join(', ');

/** One key for the team, for owners: off until somebody sets one up. */
export function TeamKey() {
  const { value: status, error, set } = useLoaded((signal) => request<Status>(PATH, { signal }), []);
  const [editing, setEditing] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [notice, setNotice] = useState('');
  const [problem, setProblem] = useState('');
  useEffect(() => setProblem(''), [status]);
  if (error) return <LoadError retry={startAgain}>{t('panels.ai.TeamKey.not_loaded')}</LoadError>;
  if (!status) return <Skeleton label={t('panels.ai.TeamKey.loading')} lines={2} />;
  const { team, used } = status;
  const asked = used.reduce((sum, one) => sum + one.asked, 0);
  return <>
    <p>{t('panels.ai.TeamKey.intro')}</p>
    {editing ? <KeyForm status={status} cancel={() => setEditing(false)} saved={(now, said) => { set(now); setEditing(false); setNotice(said); }} />
      : !team ? <Button onClick={() => { setNotice(''); setEditing(true); }}>{t('panels.ai.TeamKey.set_up')}</Button> : <>
        <p><strong>{team.on ? t('panels.ai.TeamKey.on_for', { roles: names(status, team.roles) }) : t('panels.ai.TeamKey.off')}</strong></p>
        <p class="ai-hint">{[providerLabel(status.providers, team.provider), team.model, team.has_key && t('panels.ai.AiPanel.ends_in', { hint: team.hint })].filter(Boolean).join(' · ')}</p>
        <p class="ai-note">{t('panels.ai.TeamKey.limits', { each: team.each.toLocaleString(), all: team.all.toLocaleString() })}</p>
        <div class="ai-setup-actions">
          <Button onClick={() => { setNotice(''); setEditing(true); }}>{t('panels.ai.TeamKey.change')}</Button>
          <Button variant="danger" onClick={() => setRemoving(true)}>{t('panels.ai.TeamKey.remove')}</Button>
        </div>
      </>}
    {!!used.length && <>
      <h3>{t('panels.ai.TeamKey.used', { count: asked, asked: asked.toLocaleString() })}</h3>
      <ul class="team-used">
        {used.map((one) => <li key={one.id}><span>{one.name ?? t('panels.ai.TeamKey.left')}</span>
          <span>{t('panels.ai.AiPanel.used', { count: one.asked, asked: one.asked.toLocaleString(), tokens: (one.read + one.written).toLocaleString() })}</span></li>)}
      </ul>
    </>}
    {notice && <p class="ai-note" role="status">{notice}</p>}
    {problem && <Problem>{problem}</Problem>}
    {removing && <Dialog title={t('panels.ai.TeamKey.remove')} onDismiss={() => setRemoving(false)}>
      <p>{t('panels.ai.TeamKey.remove_what')}</p>
      <div class="confirm-actions">
        <Button onClick={() => setRemoving(false)}>{t('panels.ai.TeamKey.cancel')}</Button>
        <Button variant="danger" onClick={() => {
          setRemoving(false);
          request<Status>(PATH, { method: 'DELETE' }).then((now) => { set(now); setNotice(t('panels.ai.TeamKey.removed')); }, (e) => setProblem(messageOf(e)));
        }}>{t('panels.ai.TeamKey.remove')}</Button>
      </div>
    </Dialog>}
  </>;
}
