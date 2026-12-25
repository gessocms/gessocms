import { messageOf as whyNot } from '../../api/message';
import { useEffect, useState } from 'preact/hooks';
import { can } from '../../state/role';
import { csrfFromCookie } from '../../api/csrf';
import type { GessoHost, Node, Patch } from '../../state';
import { isRecord } from '../../state/guards';
import { useFieldErrors } from '../../ui/fieldErrors';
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

function marksFor(patch: Patch): string[] {
  const ids: string[] = [];
  const walk = (n: Node) => {
    ids.push(n.id);
    for (const c of n.children) walk(c);
  };
  for (const op of patch) {
    if (op.op === 'insert') walk(op.node);
    else ids.push(op.id);
  }
  return ids;
}

function payloadOf(provider: string, model: string, secret: string, baseUrl: string): Record<string, string> {
  const body: Record<string, string> = { provider, model };
  if (secret.trim()) body.key = secret.trim();
  if (provider === 'custom') body.base_url = baseUrl.trim();
  return body;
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

  const errors = useFieldErrors();
  const asSaved = { provider: key.provider ?? 'openai', model: key.model ?? 'gpt-6.1-terra', baseUrl: key.base_url ?? '' };
  useUnsaved((!key.configured || editing) && (!!secret || differs({ provider, model, baseUrl }, asSaved)));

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
    if (!pageId || settingsOnly || !editable || !new URLSearchParams(location.search).has('assist')) return;
    const key = 'gesso:prompt:' + pageId;
    try {
      const pending = sessionStorage.getItem(key);
      if (pending) {
        setPrompt(pending);
        sessionStorage.removeItem(key);
      }
    } catch {
      setError(t('panels.ai.AiPanel.browser_storage_is_unavailable_enter'));
    }
  }, [pageId, settingsOnly, editable]);

  useEffect(() => {
    let live = true;
    send('/api/editor/ai/key', 'GET')
      .then((data) => {
        if (!live || !isKey(data)) return;
        setKey(data);
        if (Array.isArray(data.providers) && data.providers.length) setCatalog(data.providers);
        if (data.provider) setProvider(data.provider);
        if (data.model) setModel(data.model);
        if (data.base_url) setBaseUrl(data.base_url);
        setEditing(!data.configured);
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

  useEffect(() => {
    if (!proposal || !pageRoot || proposal.pageId !== pageId) return;
    const outcome = previewOutcome(pageRoot, proposal.patch, (root, patch) => host().applyPatch(root, patch));
    setConflict(!outcome.ok);
    if (!outcome.ok) return;
    host().setPreview(outcome.root, marksFor(proposal.patch));
    // Runs when the proposal is settled, whatever order that and a page update arrive in.
    return () => host().clearPreview();
  }, [proposal, pageRoot, pageId]);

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
      setEditing(true);
      host().clearPreview();
      setProposal(null);
      setConflict(false);
    } catch (err) {
      setError(whyNot(err));
    } finally {
      setBusy(false);
    }
  };

  const ask = async (e: Event) => {
    e.preventDefault();
    if (!editable || !siteId || !pageId || !key.configured) return;
    const text = prompt.trim();
    if (!text) return;
    setBusy(true);
    setError('');
    try {
      // The model reads the saved draft.
      await host().flushPersist();
      const path = `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/ai/prompts`;
      const data = await send(path, 'POST', { prompt: text, selection });
      if (!isRecord(data) || !isRecord(data.change)) throw new Error(t('panels.ai.AiPanel.unexpected_response_from_the_server'));
      const change = data.change;
      if (typeof change.id !== 'string' || !isPatch(change.patch)) throw new Error(t('panels.ai.AiPanel.the_model_returned_an_invalid'));
      if (!pageRoot) throw new Error(t('panels.ai.AiPanel.no_page_is_open'));
      setProposal({ id: change.id, pageId, patch: change.patch });
      if (isRecord(data.prompt) && typeof data.prompt.id === 'string' && typeof data.prompt.body === 'string') {
        const row = { id: data.prompt.id, body: data.prompt.body };
        setHistory((old) => [row, ...old.filter((item) => item.id !== row.id)].slice(0, 20));
      }
    } catch (err) {
      host().clearPreview();
      setProposal(null);
      setConflict(false);
      setError(whyNot(err));
    } finally {
      setBusy(false);
    }
  };

  /** `accept` is the revision that somebody has compared it with. */
  const finish = async (action: 'keep' | 'undo', accept?: number) => {
    if (!proposal || !siteId || !pageId) return;
    const sticky = host().saveError();
    if (sticky) {
      setError(sticky);
      return;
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
    } catch (err) {
      const found = isRecord(err) ? (err.clash as SuggestionClash | undefined) : undefined;
      if (found) setClash(found);
      else setError(whyNot(err));
      // If someone changed the page, show the proposal on what it is now.
      void host().pullPage?.().catch(() => {});
    } finally {
      setBusy(false);
    }
  };

  if (key.demo) return <div class="ai-panel"><p class="ai-note"><strong>{key.demo}</strong></p></div>;

  const showSetup = !key.configured || editing;
  const keyLine = key.has_key === false ? t('panels.ai.AiPanel.no_api_key') : key.hint ? t('panels.ai.AiPanel.ends_in', { hint: key.hint }) : '';

  return (
    <div class="ai-panel">
      {showSetup ? (
        <form class="ai-setup" onSubmit={saveKey}>
          {settingsOnly && <p>{t('panels.ai.AiPanel.what_it_is_for')} <a href="?tab=AI%20apps">{t('panels.ai.AiPanel.rather_connect')}</a></p>}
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
            <button class="btn-ai" type="button" disabled={!canSubmit} onClick={() => void testKey()}>{t('panels.ai.AiPanel.test_connection')}</button>
            <button class="btn-ai" type="submit" disabled={!canSubmit}>{t('panels.ai.AiPanel.save_key')}</button>
          </div>
        </form>
      ) : (
        <p class="ai-hint">
          {providerLabel(catalog, key.provider)}
          {key.model ? ` · ${key.model}` : ''}
          {keyLine ? ` · ${keyLine}` : ''}
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => setEditing(true)}>{t('panels.ai.AiPanel.edit')}</button>
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => void removeKey()}>{t('panels.ai.AiPanel.remove')}</button>
        </p>
      )}

      {!settingsOnly && <form class="ai-form" onSubmit={ask}>
        <label class="sr-only" for="ai-prompt">{t('panels.ai.AiPanel.ask_ai')}</label>
        <textarea
          id="ai-prompt"
          rows={4}
          placeholder={t('panels.ai.AiPanel.describe_a_change')}
          value={prompt}
          disabled={!editable || busy || !key.configured}
          onInput={(e) => setPrompt(e.currentTarget.value)}
        />
        <button class="btn-ai" type="submit" disabled={!editable || busy || !key.configured || !prompt.trim()}>{t('panels.ai.AiPanel.send')}</button>
      </form>}

      {proposal && pageRoot && (
        <section class="ai-proposal" aria-label={t('panels.suggestion.title')}>
          <p>{t('panels.suggestion.title')}</p>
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
          <div class="ai-actions">
            <button type="button" disabled={busy} onClick={() => void finish('keep', clash?.revision)}>{clash ? t('panels.suggestion.useAnyway') : t('panels.suggestion.keep')}</button>
            <button type="button" disabled={busy} onClick={() => void finish('undo')}>{clash ? t('panels.suggestion.keepMine') : t('panels.suggestion.discard')}</button>
          </div>
        </section>
      )}

      {notice && <p class="ai-note" role="status">{notice}</p>}
      {error && <p class="ai-error" role="alert">{error}</p>}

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
