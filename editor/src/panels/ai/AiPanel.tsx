import { useEffect, useState } from 'preact/hooks';
import { csrfFromCookie } from '../../api/csrf';
import type { GessoHost, Node, Patch } from '../../state';
import { isRecord } from '../../state/guards';
import { previewOutcome, proposalChoice, PROPOSAL_CONFLICT } from './previewTree';

declare global {
  var __gesso: GessoHost | undefined;
}

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

const PROVIDERS: { id: string; label: string }[] = [
  { id: 'openai', label: 'OpenAI' },
  { id: 'anthropic', label: 'Anthropic' },
  { id: 'google', label: 'Google' },
  { id: 'mistral', label: 'Mistral' },
  { id: 'groq', label: 'Groq' },
  { id: 'xai', label: 'xAI' },
];

interface KeyStatus {
  configured: boolean;
  provider?: string;
  hint?: string;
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
  return `The server answered ${status}.`;
}

async function send(path: string, method: string, body?: unknown): Promise<unknown> {
  const res = await fetch(path, {
    method,
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrf() },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const data: unknown = await res.json().catch(() => null);
  if (!res.ok) throw new Error(messageOf(data, res.status));
  return data;
}

function isKey(v: unknown): v is KeyStatus {
  return !!v && typeof v === 'object' && 'configured' in v && typeof v.configured === 'boolean';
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

function providerLabel(id: string | undefined): string {
  return PROVIDERS.find((p) => p.id === id)?.label ?? 'Provider';
}

export function AiPanel({ settingsOnly = false } = {}) {
  const page = host().useDoc((s) => s.page);
  const selection = host().useDoc((s) => s.selection);
  const editable = host().role === 'owner' || host().role === 'editor';
  const [key, setKey] = useState<KeyStatus>({ configured: false });
  const [editing, setEditing] = useState(false);
  const [provider, setProvider] = useState('openai');
  const [secret, setSecret] = useState('');
  const [prompt, setPrompt] = useState('');
  const [history, setHistory] = useState<PromptRow[]>([]);
  const [proposal, setProposal] = useState<Proposal | null>(null);
  const [conflict, setConflict] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const siteId = page?.siteId;
  const pageId = page?.id;
  const pageRoot = page?.root ?? null;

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
      setError('Browser storage is unavailable. Enter your prompt here.');
    }
  }, [pageId, settingsOnly, editable]);

  useEffect(() => {
    let live = true;
    send('/api/editor/ai/key', 'GET')
      .then((data) => {
        if (!live || !isKey(data)) return;
        setKey(data);
        if (data.provider) setProvider(data.provider);
        setEditing(!data.configured);
      })
      .catch((e: unknown) => {
        if (live) setError(e instanceof Error ? e.message : 'Could not load the API key.');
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
    host().clearPreview();
  }, [pageId]);

  useEffect(() => {
    if (!proposal || !pageRoot || proposal.pageId !== pageId) return;
    const outcome = previewOutcome(pageRoot, proposal.patch, (root, patch) => host().applyPatch(root, patch));
    if (outcome.ok) {
      host().setPreview(outcome.root, marksFor(proposal.patch));
      setConflict(false);
    } else {
      host().clearPreview();
      setConflict(true);
    }
  }, [proposal, pageRoot, pageId]);

  const saveKey = async (e: Event) => {
    e.preventDefault();
    if (!editable) return;
    setBusy(true);
    setError('');
    try {
      const data = await send('/api/editor/ai/key', 'PUT', { provider, key: secret });
      if (!isKey(data)) throw new Error('Unexpected response from the server.');
      setKey(data);
      setSecret('');
      setEditing(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not save the key.');
    } finally {
      setBusy(false);
    }
  };

  const removeKey = async () => {
    if (!editable) return;
    setBusy(true);
    setError('');
    try {
      const data = await send('/api/editor/ai/key', 'DELETE');
      if (!isKey(data)) throw new Error('Unexpected response from the server.');
      setKey(data);
      setEditing(true);
      host().clearPreview();
      setProposal(null);
      setConflict(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not remove the key.');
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
      const path = `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/ai/prompts`;
      const data = await send(path, 'POST', { prompt: text, selection });
      if (!isRecord(data) || !isRecord(data.change)) throw new Error('Unexpected response from the server.');
      const change = data.change;
      if (typeof change.id !== 'string' || !isPatch(change.patch)) throw new Error('The model returned an invalid change.');
      if (!pageRoot) throw new Error('No page is open.');
      setProposal({ id: change.id, pageId, patch: change.patch });
      if (isRecord(data.prompt) && typeof data.prompt.id === 'string' && typeof data.prompt.body === 'string') {
        const row = { id: data.prompt.id, body: data.prompt.body };
        setHistory((old) => [row, ...old.filter((item) => item.id !== row.id)].slice(0, 20));
      }
    } catch (err) {
      host().clearPreview();
      setProposal(null);
      setConflict(false);
      setError(err instanceof Error ? err.message : 'The request failed.');
    } finally {
      setBusy(false);
    }
  };

  const finish = async (action: 'keep' | 'undo') => {
    if (!proposal || !siteId || !pageId) return;
    const sticky = host().saveError();
    if (sticky) {
      setError(sticky);
      return;
    }
    if (action === 'keep' && conflict) return;
    setBusy(true);
    setError('');
    try {
      const path = `/api/editor/sites/${encodeURIComponent(siteId)}/pages/${encodeURIComponent(pageId)}/changes/${encodeURIComponent(proposal.id)}/${action}`;
      if (action === 'keep') {
        await host().enqueuePersist(() => send(path, 'POST', {}));
        try {
          host().store.applyKept(proposal.patch);
        } catch {
          throw new Error('The change was kept, but the page did not update.');
        }
      } else {
        await host().flushPersist();
        await send(path, 'POST', {});
      }
      host().clearPreview();
      setProposal(null);
      setConflict(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not update the proposal.');
    } finally {
      setBusy(false);
    }
  };

  const showSetup = !key.configured || editing;

  return (
    <div class="ai-panel">
      {showSetup ? (
        <form class="ai-setup" onSubmit={saveKey}>
          <label class="field">
            Provider
            <select value={provider} disabled={!editable || busy} onChange={(e) => setProvider(e.currentTarget.value)}>
              {PROVIDERS.map((p) => (
                <option key={p.id} value={p.id}>{p.label}</option>
              ))}
            </select>
          </label>
          <label class="field">
            API key
            <input
              type="password"
              autoComplete="off"
              spellcheck={false}
              value={secret}
              disabled={!editable || busy}
              onInput={(e) => setSecret(e.currentTarget.value)}
            />
          </label>
          <button class="btn-ai" type="submit" disabled={!editable || busy || secret.trim().length < 8}>Save key</button>
        </form>
      ) : (
        <p class="ai-hint">
          {providerLabel(key.provider)} · ends in {key.hint}
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => setEditing(true)}>API key</button>
          <button type="button" class="content-link" disabled={!editable || busy} onClick={() => void removeKey()}>Remove</button>
        </p>
      )}

      {!settingsOnly && <form class="ai-form" onSubmit={ask}>
        <label class="sr-only" for="ai-prompt">Ask AI</label>
        <textarea
          id="ai-prompt"
          rows={4}
          placeholder="Describe a change"
          value={prompt}
          disabled={!editable || busy || !key.configured}
          onInput={(e) => setPrompt(e.currentTarget.value)}
        />
        <button class="btn-ai" type="submit" disabled={!editable || busy || !key.configured || !prompt.trim()}>Send</button>
      </form>}

      {proposal && (
        <div class="ai-proposal">
          <p>Proposed change</p>
          <div class="ai-actions">
            <button type="button" disabled={busy || !proposalChoice(conflict).keep} onClick={() => void finish('keep')}>Keep</button>
            <button type="button" disabled={busy || !proposalChoice(conflict).undo} onClick={() => void finish('undo')}>Undo</button>
          </div>
        </div>
      )}

      {conflict && <p class="ai-error" role="alert">{PROPOSAL_CONFLICT}</p>}
      {error && <p class="ai-error" role="alert">{error}</p>}

      {history.length > 0 && (
        <div class="ai-history">
          <h2>History</h2>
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
