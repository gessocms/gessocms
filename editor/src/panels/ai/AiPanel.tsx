import { messageOf as whyNot } from '../../api/message';
import { render } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { inSettings, NoAnswer, talk, usedText, type Use } from '../../assist/talk';
import { Trouble } from '../../assist/Trouble';
import { can, everywhere } from '../../state/role';
import { csrfFromCookie } from '../../api/csrf';
import type { GessoHost, Patch } from '../../state';
import { isRecord } from '../../state/guards';
import { Button, Dialog } from '../../ui/controls';
import { useFieldErrors } from '../../ui/fieldErrors';
import { Skeleton } from '../../ui/kit';
import { LoadError, startAgain, useLoaded } from '../../ui/loaded';
import { differs, useUnsaved } from '../../ui/unsaved';
import {
  CUSTOM_MODEL,
  isPreset,
  modelOk,
  PROVIDERS,
  providerLabel,
  providerOf,
  type ProviderInfo,
} from './models';
import { clashOf, rowOf, type SuggestionClash } from './clash';
import { previewOutcome } from './previewTree';
import './clash.css';
import { t } from '../../words';

declare global {
  var __gesso: GessoHost | undefined;
}

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('panels.ai.AiPanel.gesso_not_booted'));
  return h;
}

interface KeyStatus {
  configured: boolean;
  has_key?: boolean;
  allow_local_ai?: boolean;
  provider?: string;
  model?: string;
  base_url?: string;
  hint?: string;
  providers?: ProviderInfo[];
  /** What was used this month, when there was something. */
  used?: { asked: number; read: number; written: number };
  /** Whether this person sets up the key of the team. */
  owner?: boolean;
  /** The key that the team shares with this person. Their own comes first. */
  team?: { provider: string | null; model: string; asked: number; each: number };
  /** Set in the demo: why there is no AI, as a sentence. */
  demo?: string;
}

interface PromptRow {
  id: string;
  body: string;
}

interface Proposal {
  id: string;
  pageId: string;
  patch: Patch;
}

function csrf(): string {
  return csrfFromCookie(document.cookie);
}

function messageOf(data: unknown, status: number): string {
  if (data && typeof data === 'object' && 'message' in data && typeof data.message === 'string') return data.message;
  return t('panels.ai.AiPanel.the_server_answered', { status });
}

async function send(path: string, method: string, body?: unknown): Promise<unknown> {
  const res = await fetch(path, {
    method,
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrf() },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const data: unknown = await res.json().catch(() => null);
  if (!res.ok) {
    throw Object.assign(new Error(messageOf(data, res.status)), { field: isRecord(data) ? data.field : undefined, clash: clashOf(data) });
  }
  return data;
}

function isKey(v: unknown): v is KeyStatus {
  return !!v && typeof v === 'object' && 'configured' in v && typeof (v as KeyStatus).configured === 'boolean';
}

function isPatch(v: unknown): v is Patch {
  if (!Array.isArray(v) || v.length === 0 || v.length > 256) return false;
  return v.every((op) => {
    if (!isRecord(op) || typeof op.op !== 'string') return false;
    if (op.op === 'insert') return isRecord(op.node);
    return typeof op.id === 'string';
  });
}

function payloadOf(provider: string, model: string, secret: string, baseUrl: string): Record<string, string> {
  const body: Record<string, string> = { provider, model };
  if (secret.trim()) body.key = secret.trim();
  if (provider === 'custom') body.base_url = baseUrl.trim();
  return body;
}

async function loadCompared(): Promise<typeof import('./Compared')> {
  const url = './compared.js';
  return import.meta.env.DEV ? import('./Compared') : import(/* @vite-ignore */ url);
}

type Choice = 'keep' | 'without' | undefined;
/** Publishing sends the page without the suggestion that the canvas shows. Lies over the page: on a phone the panel is not on screen. */
function askFirst(): Promise<Choice> {
  const box = document.body.appendChild(document.createElement('div'));
  return new Promise((settle) => {
    const done = (choice?: Choice) => {
      render(null, box);
      box.remove();
      settle(choice);
    };
    render(
      <Dialog title={t('panels.suggestion.first')} onDismiss={() => done()}>
        <p>{t('panels.suggestion.firstWhy')}</p>
        <div class="ai-first">
          <Button onClick={() => done('without')}>{t('panels.suggestion.without')}</Button>
          <Button variant="primary" onClick={() => done('keep')}>{t('suggest.keep_publish')}</Button>
        </div>
      </Dialog>, box);
  });
}

/** One key for everybody, which an owner sets up once. It loads when they look. */
function ForTeam() {
  const [open, setOpen] = useState(false);
  const { value: mod, error } = useLoaded(async (): Promise<typeof import('./TeamKey') | undefined> => {
    const url = './teamKey.js';
    return open ? (import.meta.env.DEV ? import('./TeamKey') : import(/* @vite-ignore */ url)) : undefined;
  }, [open]);
  return <details class="for-team" onToggle={(e) => setOpen(e.currentTarget.open)}>
    <summary>{t('panels.ai.AiPanel.team_title')}</summary>
    {mod ? <mod.TeamKey /> : error ? <LoadError retry={startAgain}>{t('panels.ai.TeamKey.not_loaded')}</LoadError> : open && <Skeleton label={t('panels.ai.TeamKey.loading')} lines={2} />}
  </details>;
}

export function AiPanel({ settingsOnly = false } = {}) {
  const page = host().useDoc((s) => s.page);
  const selection = host().useDoc((s) => s.selection);
  const editable = can('edit');
  const [key, setKey] = useState<KeyStatus>({ configured: false });
  const [catalog, setCatalog] = useState<ProviderInfo[]>(PROVIDERS);
  const [editing, setEditing] = useState(false);
  const [provider, setProvider] = useState('openai');
  const [model, setModel] = useState('gpt-6.1-terra');
  const [secret, setSecret] = useState('');
  const [baseUrl, setBaseUrl] = useState('');
  const [prompt, setPrompt] = useState('');
  const [history, setHistory] = useState<PromptRow[]>([]);
  const [proposal, setProposal] = useState<Proposal | null>(null);
  const [conflict, setConflict] = useState(false);
  const [clash, setClash] = useState<SuggestionClash>();
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [busy, setBusy] = useState(false);
  /** What the model is writing, while it does. */
  const [coming, come] = useState<{ text: string; again?: boolean }>();
  const [refused, refuse] = useState<NoAnswer>();
  const [use, tellUse] = useState<Use>();
  const [note, say] = useState('');
  const running = useRef<AbortController | undefined>(undefined);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => () => running.current?.abort(), [page?.id]);

  const errors = useFieldErrors();
  const asSaved = { provider: key.provider ?? 'openai', model: key.model ?? 'gpt-6.1-terra', baseUrl: key.base_url ?? '' };
  useUnsaved((!key.configured || editing) && (!!secret || differs({ provider, model, baseUrl }, asSaved)));

  const { team } = key;
  const ready = key.configured || !!team;
  const siteId = page?.siteId;
  const pageId = page?.id;
  const pageRoot = page?.root ?? null;
  const presets = providerOf(catalog, provider)?.models ?? [];
  const customModel = provider === 'custom' || !isPreset(catalog, provider, model);
  const needsKey = provider !== 'custom' && !(key.configured && key.provider === provider && key.has_key !== false);
  const canSubmit =
    editable &&
    !busy &&
    modelOk(provider, model) &&
    (provider !== 'custom' || baseUrl.trim().length >= 8) &&
    (!needsKey || secret.trim().length >= 8);

  useEffect(() => {
    let live = true;
    send('/api/editor/ai/key', 'GET')
      .then((data) => {
        if (!live || !isKey(data)) return;
        setKey(data);
        host().ai = data.configured || !!data.team;
        if (Array.isArray(data.providers) && data.providers.length) setCatalog(data.providers);
        if (data.provider) setProvider(data.provider);
        if (data.model) setModel(data.model);
        if (data.base_url) setBaseUrl(data.base_url);
        setEditing(!data.configured && !data.team);
      })
      .catch((e: unknown) => {
        if (live) setError(whyNot(e));
      });
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    if (!siteId || !pageId) return;
    let live = true;
    const path = `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/ai/prompts`;
    send(path, 'GET')
      .then((data) => {
        if (!live || !isRecord(data) || !Array.isArray(data.prompts)) return;
        const rows: PromptRow[] = [];
        for (const row of data.prompts) {
          if (isRecord(row) && typeof row.id === 'string' && typeof row.body === 'string') {
            rows.push({ id: row.id, body: row.body });
          }
        }
        setHistory(rows);
      })
      .catch(() => {
        if (live) setHistory([]);
      });
    return () => {
      live = false;
    };
  }, [siteId, pageId]);

  useEffect(() => {
    setProposal(null);
    setConflict(false);
  }, [pageId]);
  useEffect(() => setClash(undefined), [proposal]);

  const outcome = useMemo(
    () => (proposal && pageRoot && proposal.pageId === pageId ? previewOutcome(pageRoot, proposal.patch, (root, patch) => host().applyPatch(root, patch)) : undefined),
    [proposal, pageRoot, pageId],
  );
  const { value: compare, error: unread } = useLoaded(async () => (proposal ? loadCompared() : undefined), [!!proposal]);
  useEffect(() => {
    if (!outcome) return;
    setConflict(!outcome.ok);
    if (!outcome.ok || !compare) return;
    host().setPreview(...compare.marked(pageRoot!, outcome.root));
    // Runs when the proposal is settled, whatever order that and a page update arrive in.
    return () => host().clearPreview();
  }, [outcome, compare]);

  const saveKey = async (e: Event) => {
    e.preventDefault();
    if (!canSubmit) return;
    setBusy(true);
    setError('');
    errors.clear();
    setNotice('');
    try {
      const data = await send('/api/editor/ai/key', 'PUT', payloadOf(provider, model, secret, baseUrl));
      if (!isKey(data)) throw new Error(t('panels.ai.AiPanel.unexpected_response_from_the_server'));
      setKey(data);
      host().ai = true;
      setSecret('');
      setEditing(false);
    } catch (err) {
      errors.fail(err);
    } finally {
      setBusy(false);
    }
  };

  const testKey = async () => {
    if (!canSubmit) return;
    setBusy(true);
    setError('');
    errors.clear();
    setNotice('');
    try {
      const data = await send('/api/editor/ai/key/test', 'POST', payloadOf(provider, model, secret, baseUrl));
      if (!isRecord(data) || data.ok !== true) throw new Error(t('panels.ai.AiPanel.the_provider_did_not_answer'));
      setNotice(t('panels.ai.AiPanel.connection_succeeded'));
    } catch (err) {
      errors.fail(err);
    } finally {
      setBusy(false);
    }
  };

  const removeKey = async () => {
    if (!editable || !confirm(t('panels.ai.AiPanel.remove_the_saved_api_key'))) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const data = await send('/api/editor/ai/key', 'DELETE');
      if (!isKey(data)) throw new Error(t('panels.ai.AiPanel.unexpected_response_from_the_server'));
      setKey(data);
      host().ai = !!data.team;
      setEditing(!data.team);
      host().clearPreview();
      setProposal(null);
      setConflict(false);
    } catch (err) {
      setError(whyNot(err));
    } finally {
      setBusy(false);
    }
  };

  const ask = async (wish: string) => {
    const text = wish.trim();
    if (!editable || busy || !siteId || !pageId || !ready || !text) return;
    const { signal } = (running.current = new AbortController());
    setBusy(true);
    setError('');
    refuse(undefined);
    say('');
    come({ text: '' });
    try {
      // The model reads the saved draft.
      await host().flushPersist();
      const { done, used } = await talk(siteId, { do: 'edit', page: pageId, prompt: text, selection }, {
        signal,
        text: (piece) => signal.aborted || come((now) => ({ ...now, text: (now?.text ?? '') + piece })),
        again: () => signal.aborted || come({ text: '', again: true }),
      });
      if (signal.aborted) return;
      tellUse(used);
      if (team && !key.configured) setKey((now) => ({ ...now, team: { ...team, asked: used?.month?.asked ?? team.asked } }));
      const change = done.change;
      if (!isRecord(change) || typeof change.id !== 'string' || !isPatch(change.patch)) throw new Error(t('panels.ai.AiPanel.the_model_returned_an_invalid'));
      setProposal({ id: change.id, pageId, patch: change.patch });
      if (typeof done.note === 'string') say(done.note);
      const { prompt } = done;
      if (isRecord(prompt) && typeof prompt.id === 'string' && typeof prompt.body === 'string') {
        const row = { id: prompt.id, body: prompt.body };
        setHistory((old) => [row, ...old.filter((item) => item.id !== row.id)].slice(0, 20));
      }
    } catch (err) {
      if (signal.aborted) return;
      host().clearPreview();
      setProposal(null);
      setConflict(false);
      if (!(err instanceof NoAnswer)) return setError(whyNot(err));
      refuse(err);
      tellUse(err.used);
    } finally {
      if (running.current?.signal === signal) {
        setBusy(false);
        come(undefined);
      }
    }
  };
  const cancel = () => {
    running.current?.abort();
    running.current = undefined;
    setBusy(false);
    come(undefined);
  };
  /** What people want most often, for the block that is selected. */
  const wishes = [t('panels.ai.AiPanel.wish.shorten'), t('panels.ai.AiPanel.wish.fix'), t('panels.ai.AiPanel.wish.friendly')];

  /** `accept` is the revision that somebody has compared it with. */
  const finish = async (action: 'keep' | 'undo', accept?: number) => {
    if (!proposal || !siteId || !pageId) return;
    const sticky = host().saveError();
    if (sticky) {
      setError(sticky);
      return false;
    }
    setBusy(true);
    setError('');
    try {
      const path = `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/changes/${encodeURIComponent(proposal.id)}/${action}`;
      if (action === 'keep') {
        await host().enqueuePersist(async (seen) => {
          const saved = await send(path, 'POST', { ...seen, accept });
          // The server fits it to the page as it is now, and that may leave nothing to do.
          const patch = isRecord(saved) && Array.isArray(saved.patch) ? (saved.patch as Patch) : proposal.patch;
          try {
            host().store.applyKept(patch);
          } catch {
            throw new Error(t('panels.suggestion.kept'));
          }
          return saved;
        });
      } else {
        await host().flushPersist();
        await send(path, 'POST', {});
      }
      host().clearPreview();
      setProposal(null);
      setConflict(false);
      // The buttons go with it. Whoever asked goes on where they ask.
      requestAnimationFrame(() => field.current?.focus());
      return true;
    } catch (err) {
      const found = isRecord(err) ? (err.clash as SuggestionClash | undefined) : undefined;
      if (found) setClash(found);
      else setError(whyNot(err));
      // If someone changed the page, show the proposal on what it is now.
      void host().pullPage?.().catch(() => {});
      return false;
    } finally {
      setBusy(false);
    }
  };
  const settled = useRef(finish);
  settled.current = finish;
  const onCanvas = !!proposal && proposal.pageId === pageId && !conflict;
  useEffect(() => {
    if (!onCanvas) return;
    host().undecided = async () => {
      const choice = await askFirst();
      if (choice === 'keep' && !(await settled.current('keep'))) throw new Error(t('panels.suggestion.notKept'));
      return !!choice;
    };
    return () => void (host().undecided = undefined);
  }, [onCanvas]);

  if (key.demo) return <div class="ai-panel"><p class="ai-note"><strong>{key.demo}</strong></p></div>;

  const showSetup = ready ? editing : true;
  const keyLine = key.has_key === false ? t('panels.ai.AiPanel.no_api_key') : key.hint ? t('panels.ai.AiPanel.ends_in', { hint: key.hint }) : '';

  return (
    <div class="ai-panel">
      {showSetup ? (
        <form class="ai-setup" onSubmit={saveKey}>
          {settingsOnly && <p>{t('panels.ai.AiPanel.what_it_is_for')} {everywhere() && <a href="?tab=AI%20apps">{t('panels.ai.AiPanel.rather_connect')}</a>}</p>}
          {settingsOnly && <p>{t('panels.ai.AiPanel.only_you')}</p>}
          <label class="field">
            {t('panels.ai.AiPanel.provider')}
            <select
              value={provider}
              disabled={!editable || busy}
              onChange={(e) => {
                const id = e.currentTarget.value;
                setProvider(id);
                const next = providerOf(catalog, id);
                if (next) setModel(next.default_model);
              }}
            >
              {catalog.map((p) => (
                <option key={p.id} value={p.id}>{p.label}</option>
              ))}
            </select>
          </label>
          {provider === 'custom' && (
            <label class="field">
              {t('panels.ai.AiPanel.base_url')}
              <input
                type="url"
                autoComplete="off"
                spellcheck={false}
                placeholder="http://127.0.0.1:11434/v1"
                value={baseUrl}
                disabled={!editable || busy}
                onInput={(e) => setBaseUrl(e.currentTarget.value)}
                {...errors.at('base_url')}
              />
              {errors.note('base_url')}
            </label>
          )}
          <label class="field">
            {t('panels.ai.AiPanel.model', { value: presets.length > 0 ? (
              <select
                value={customModel ? CUSTOM_MODEL : model}
                disabled={!editable || busy}
                onChange={(e) => {
                  const v = e.currentTarget.value;
                  if (v === CUSTOM_MODEL) {
                    if (isPreset(catalog, provider, model)) setModel('');
                    return;
                  }
                  setModel(v);
                }}
              >
                {presets.map((m) => (
                  <option key={m.id} value={m.id}>{m.label}</option>
                ))}
                <option value={CUSTOM_MODEL}>{t('panels.ai.AiPanel.custom_model_id')}</option>
              </select>
            ) : null, customModel: (customModel || presets.length === 0) && (
              <input
                type="text"
                autoComplete="off"
                spellcheck={false}
                placeholder={providerOf(catalog, provider)?.default_model ?? t('panels.ai.AiPanel.model_id')}
                value={model}
                disabled={!editable || busy}
                onInput={(e) => setModel(e.currentTarget.value)}
                {...errors.at('model')}
              />
            ), note: errors.note('model') })}
          </label>
          <label class="field">
            {t('panels.ai.AiPanel.api_key')}{provider === 'custom' ? t('panels.ai.AiPanel.optional') : ''}
            <input
              type="password"
              autoComplete="off"
              spellcheck={false}
              value={secret}
              disabled={!editable || busy}
              onInput={(e) => setSecret(e.currentTarget.value)}
              {...errors.at('key')}
            />
            {errors.note('key')}
          </label>
          {provider === 'custom' && key.allow_local_ai === false && (
            <p class="ai-note">{t('panels.ai.AiPanel.local_and_lan_addresses_are')}</p>
          )}
          {errors.rest()}
          <div class="ai-setup-actions">
            {team && !key.configured && <button class="btn-ai" type="button" disabled={busy} onClick={() => setEditing(false)}>{t('assist.Assist.cancel')}</button>}
            <button class="btn-ai" type="button" disabled={!canSubmit} onClick={() => void testKey()}>{t('panels.ai.AiPanel.test_connection')}</button>
            <button class="btn-ai" type="submit" disabled={!canSubmit}>{t('panels.ai.AiPanel.save_key')}</button>
          </div>
        </form>
      ) : team && !key.configured ? (
        <div class="ai-team">
          {settingsOnly && <p>{t('panels.ai.AiPanel.team', { provider: providerLabel(catalog, team.provider ?? ''), model: team.model })}</p>}
          <p>{t('panels.ai.AiPanel.team_left', { count: team.asked, asked: team.asked.toLocaleString(), each: team.each.toLocaleString() })}</p>
          <p><button type="button" class="content-link" disabled={!editable || busy} onClick={() => setEditing(true)}>{t('panels.ai.AiPanel.team_own')}</button></p>
        </div>
      ) : (
        <p class="ai-hint">
          {providerLabel(catalog, key.provider)}
          {key.model ? ` · ${key.model}` : ''}
          {keyLine ? ` · ${keyLine}` : ''}
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => setEditing(true)}>{t('panels.ai.AiPanel.edit')}</button>
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => void removeKey()}>{t('panels.ai.AiPanel.remove')}</button>
        </p>
      )}

      {settingsOnly && key.configured && !showSetup && <p class="ai-note">{t('panels.ai.AiPanel.where')} {t('panels.ai.AiPanel.only_you')}</p>}
      {settingsOnly && key.used && <p class="ai-note">{t('panels.ai.AiPanel.used', { count: key.used.asked, asked: key.used.asked.toLocaleString(), tokens: (key.used.read + key.used.written).toLocaleString() })}</p>}

      {settingsOnly && key.owner && <ForTeam />}

      {!settingsOnly && ready && <form class="ai-form" onSubmit={(e) => {
        e.preventDefault();
        void ask(prompt);
      }}>
        {selection && selection !== pageRoot?.id && !proposal && <div class="ai-wishes" role="group" aria-label={t('panels.ai.AiPanel.wish.about')}>
          <span>{t('panels.ai.AiPanel.wish.about')}</span>
          {wishes.map((wish) => <button type="button" class="content-link" key={wish} disabled={!editable || busy} onClick={() => void ask(wish)}>{wish}</button>)}
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => {
            setPrompt(t('panels.ai.AiPanel.wish.into'));
            field.current?.focus();
          }}>{t('assist.Assist.translate')}</button>
        </div>}
        <label class="sr-only" for="ai-prompt">{t('panels.ai.AiPanel.ask_ai')}</label>
        <textarea
          ref={field}
          id="ai-prompt"
          rows={4}
          placeholder={t('panels.ai.AiPanel.describe_a_change')}
          value={prompt}
          maxLength={3000}
          disabled={!editable || busy}
          onInput={(e) => setPrompt(e.currentTarget.value)}
        />
        {coming
          ? <button class="btn-ai" type="button" onClick={cancel}>{t('assist.Assist.cancel')}</button>
          : <button class="btn-ai" type="submit" disabled={!editable || busy || !prompt.trim()}>{t('panels.ai.AiPanel.send')}</button>}
      </form>}

      {coming && <div class="ai-coming">
        <p role="status">{coming.again ? t('assist.Assist.again') : t('assist.Assist.writing')}</p>
        {coming.text && <p class="ai-words" aria-hidden="true">{coming.text}</p>}
      </div>}

      {proposal && pageRoot && (
        <section class="ai-proposal" aria-label={t('panels.suggestion.title')}>
          <p>{note || t('panels.suggestion.title')}</p>
          {clash ? (
            <div class="ai-clash" role="alert">
              <p>{clash.message || t('panels.suggestion.compare')}</p>
              {clash.differences.map((d) => {
                const row = rowOf(d, pageRoot);
                return (
                  <dl key={d.node + d.field}>
                    <dt>{row.what}</dt>
                    <dd><small>{t('panels.suggestion.before')}</small>{row.before}</dd>
                    <dd><small>{t('panels.suggestion.suggested')}</small>{row.suggested}</dd>
                    <dd><small>{t('panels.suggestion.now')}</small>{row.now}</dd>
                  </dl>
                );
              })}
            </div>
          ) : conflict && <p class="ai-note" role="status">{t('panels.suggestion.stale')}</p>}
          {outcome?.ok && !clash && (compare ? <compare.Compared before={pageRoot} after={outcome.root} siteId={siteId} />
            : unread ? <LoadError retry={startAgain}>{t('panels.ai.AiPanel.couldnt_load_the_changes')}</LoadError> : <Skeleton label={t('suggest.loading')} lines={2} />)}
          <div class="ai-actions">
            <button type="button" disabled={busy || (!!outcome?.ok && !clash && !compare)} onClick={() => void finish('keep', clash?.revision)}>{clash ? t('panels.suggestion.useAnyway') : t('panels.suggestion.keep')}</button>
            <button type="button" disabled={busy} onClick={() => void finish('undo')}>{clash ? t('panels.suggestion.keepMine') : t('panels.suggestion.discard')}</button>
          </div>
        </section>
      )}

      {notice && <p class="ai-note" role="status">{notice}</p>}
      {error && <p class="ai-error" role="alert">{error}</p>}
      {refused && (inSettings(refused.code)
        ? <p class="load-problem" role="alert"><span>{refused.message}</span> <button type="button" class="g-button g-button--secondary" onClick={() => setEditing(true)}>{t('panels.ai.AiPanel.edit')}</button></p>
        : <Trouble cause={refused} />)}
      {use && use.read + use.written > 0 && !settingsOnly && <p class="ai-note">{usedText(use)}</p>}

      {history.length > 0 && (
        <div class="ai-history">
          <h2>{t('panels.ai.AiPanel.history')}</h2>
          <ul>
            {history.map((row) => (
              <li key={row.id}>
                <button type="button" onClick={() => setPrompt(row.body)}>{row.body}</button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
