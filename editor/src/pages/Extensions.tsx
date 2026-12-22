import { useEffect, useMemo, useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { useFieldErrors, type FieldErrors } from '../ui/fieldErrors';
import { differs, mayLeave, useUnsaved } from '../ui/unsaved';
import { withApproval, type Send } from './approvals';
import {
  createHttpExtensions,
  markUninstalled,
  replaceItem,
  type ExtensionsApi,
  type FieldError,
} from './extensionsApi';
import {
  CATEGORIES,
  TABS,
  configValue,
  official,
  reduce,
  schemaFields,
  visible,
  INITIAL,
  type Catalog,
  type ExtensionItem,
  type MarketTab,
  type SchemaField,
} from './marketplace';
import './extensions.css';

function err(e: unknown): FieldError | null {
  if (e && typeof e === 'object' && 'message' in e && 'status' in e) {
    const o = e as FieldError;
    if (typeof o.message === 'string' && typeof o.status === 'number') {
      return { status: o.status, message: o.message, field: typeof o.field === 'string' ? o.field : null };
    }
  }
  return null;
}

function fromWorkspace(tab: string): MarketTab {
  return tab === 'Integrations' ? 'integrations' : 'discover';
}

function Badge({ item }: { item: ExtensionItem }) {
  return (
    <div class="ext-meta">
      {item.verified && <span class="ext-badge ext-badge-on">Verified</span>}
      {official(item) && <span class="ext-badge">Official</span>}
      <span class="ext-badge">{item.category}</span>
      <span class="ext-badge">v{item.version}</span>
    </div>
  );
}

function Pills({ item }: { item: ExtensionItem }) {
  return (
    <div class="ext-pills">
      {item.permissions.map((p) => (
        <span key={p}>{p}</span>
      ))}
    </div>
  );
}

function Field({
  field,
  value,
  disabled,
  errors,
  onChange,
}: {
  field: SchemaField;
  value: string | number | boolean;
  disabled: boolean;
  errors: FieldErrors;
  onChange: (v: string | number | boolean) => void;
}) {
  if (field.type === 'boolean') {
    return (
      <label class="field">
        <span>
          <input
            type="checkbox"
            checked={value === true}
            disabled={disabled}
            onChange={(e) => onChange((e.target as HTMLInputElement).checked)}
            {...errors.at(field.key)}
          />{' '}
          {field.title}
        </span>
        {errors.note(field.key)}
      </label>
    );
  }
  if (field.options) {
    return (
      <label class="field">
        <span>{field.title}</span>
        <select
          value={String(value)}
          disabled={disabled}
          onChange={(e) => onChange((e.target as HTMLSelectElement).value)}
          {...errors.at(field.key)}
        >
          {field.options.map((o) => (
            <option key={o} value={o}>
              {o}
            </option>
          ))}
        </select>
        {errors.note(field.key)}
      </label>
    );
  }
  if (field.type === 'integer') {
    return (
      <label class="field">
        <span>{field.title}</span>
        <input
          type="number"
          value={String(value)}
          min={field.minimum}
          max={field.maximum}
          disabled={disabled}
          onInput={(e) => onChange(Number((e.target as HTMLInputElement).value))}
          {...errors.at(field.key)}
        />
        {errors.note(field.key)}
      </label>
    );
  }
  return (
    <label class="field">
      <span>{field.title}</span>
      <input
        type="text"
        value={String(value)}
        maxLength={field.maxLength}
        disabled={disabled}
        onInput={(e) => onChange((e.target as HTMLInputElement).value)}
        {...errors.at(field.key)}
      />
      {errors.note(field.key)}
    </label>
  );
}

function ConfigPanel({
  item,
  canConfigure,
  save,
}: {
  item: ExtensionItem;
  canConfigure: boolean;
  save: (config: Record<string, unknown>) => Promise<void>;
}) {
  const fields = schemaFields(item.configSchema);
  const [draft, setDraft] = useState<Record<string, unknown>>(item.config);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  useUnsaved(item.installed && differs(draft, item.config));
  useEffect(() => {
    setDraft(item.config);
  }, [item.config]);
  if (!item.installed) {
    return (
      <aside class="ext-config">
        <h2>Configure</h2>
        <p>Install this extension to edit its settings.</p>
      </aside>
    );
  }
  if (fields.length === 0) {
    return (
      <aside class="ext-config">
        <h2>{item.name}</h2>
        <p>No settings.</p>
      </aside>
    );
  }
  return (
    <form
      class="ext-config"
      onSubmit={async (e) => {
        e.preventDefault();
        setBusy(true);
        errors.clear();
        try {
          await save(draft);
        } catch (cause) {
          errors.fail(cause);
        } finally {
          setBusy(false);
        }
      }}
    >
      <h2>{item.name}</h2>
      {fields.map((f) => (
        <Field
          key={f.key}
          field={f}
          value={configValue(draft, f)}
          disabled={!canConfigure || busy}
          errors={errors}
          onChange={(v) => {
            errors.clear();
            setDraft({ ...draft, [f.key]: v });
          }}
        />
      ))}
      {errors.rest()}
      <Button variant="primary" type="submit" disabled={!canConfigure || busy}>
        Save
      </Button>
    </form>
  );
}

export function Extensions({
  tab,
  siteId,
  writer,
  titled = true,
  api,
}: {
  tab: string;
  siteId: string;
  writer: boolean;
  titled?: boolean;
  api?: ExtensionsApi;
}) {
  const client = useMemo(() => api ?? createHttpExtensions(), [api]);
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [state, setState] = useState({ ...INITIAL, tab: fromWorkspace(tab) });
  const dispatch = (action: Parameters<typeof reduce>[1]) => {
    // Another tab or extension replaces the open settings.
    if (action.type !== 'query' && !mayLeave()) return;
    setState((s) => reduce(s, action));
  };
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [actionErr, setActionErr] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [probe, setProbe] = useState('');

  useEffect(() => {
    dispatch({ type: 'tab', tab: fromWorkspace(tab) });
  }, [tab]);

  useEffect(() => {
    let live = true;
    client
      .list(siteId)
      .then((c) => {
        if (live) setCatalog(c);
      })
      .catch((e) => {
        if (live) setLoadErr(err(e)?.message ?? 'Couldn’t load extensions.');
      });
    return () => {
      live = false;
    };
  }, [client, siteId]);

  const items = catalog?.extensions ?? [];
  const shown = useMemo(() => visible(items, state), [items, state]);
  const selected = items.find((e) => e.id === state.selectedId) ?? shown[0] ?? null;
  const can = writer && catalog?.canConfigure === true;

  const run = (id: string, fn: () => Promise<void>) => {
    if (busy) return;
    setBusy(id);
    setActionErr(null);
    fn()
      .catch((e) => setActionErr(err(e)?.message ?? 'Request failed'))
      .finally(() => setBusy(null));
  };

  // Extensions change every published page at once.
  const change = async (send: Send<ExtensionItem>) => {
    const done = await withApproval('manageSettings', null, send);
    if (done) setCatalog((c) => (c ? { ...c, extensions: replaceItem(c.extensions, done.value) } : c));
  };

  async function test(path: string) {
    setBusy('probe');
    try {
      const res = await fetch(path, { credentials: 'omit' });
      if (!res.ok) throw Error();
      setProbe(JSON.stringify(await res.json(), null, 2).slice(0, 4000));
    } catch {
      setProbe('Endpoint unavailable. Check the public site configuration.');
    } finally {
      setBusy(null);
    }
  }

  return (
    <section class="extension-view">
      {titled && <h1>Extensions</h1>}
      <p>First-party add-ons for published HTML. CSP-safe, no inline scripts.</p>
      <div class="analysis-tabs" role="tablist" aria-label="Marketplace">
        {TABS.map((t) => (
          <Button
            key={t.id}
            variant={state.tab === t.id ? 'primary' : undefined}
            role="tab"
            aria-selected={state.tab === t.id}
            onClick={() => dispatch({ type: 'tab', tab: t.id })}
          >
            {t.label}
          </Button>
        ))}
        {state.tab !== 'integrations' && (
          <input
            class="g-input"
            type="search"
            placeholder="Search"
            value={state.query}
            aria-label="Search extensions"
            onInput={(e) => dispatch({ type: 'query', query: (e.target as HTMLInputElement).value })}
          />
        )}
      </div>
      {state.tab === 'discover' && (
        <div class="catalog-filter" role="group" aria-label="Category">
          {CATEGORIES.map((c) => (
            <button
              key={c.id}
              type="button"
              aria-pressed={state.category === c.id}
              onClick={() => dispatch({ type: 'category', category: c.id })}
            >
              {c.label}
            </button>
          ))}
        </div>
      )}
      {loadErr && <p role="alert">{loadErr}</p>}
      {actionErr && <p role="alert">{actionErr}</p>}
      {!loadErr && !catalog && <p>Loading…</p>}
      {catalog && state.tab !== 'integrations' && shown.length === 0 && (
        <p>{state.tab === 'installed' ? 'Nothing installed yet.' : 'No extensions match.'}</p>
      )}
      {catalog && state.tab === 'discover' && (
        <div class="ext-grid">
          {shown.map((item) => (
            <article key={item.id}>
              <h3>{item.name}</h3>
              <Badge item={item} />
              <p>{item.summary}</p>
              <Pills item={item} />
              {item.installed ? (
                <Button disabled={!can || busy === item.id} onClick={() => dispatch({ type: 'select', id: item.id })}>
                  Configure
                </Button>
              ) : (
                <Button
                  variant="primary"
                  disabled={!can || busy === item.id}
                  onClick={() =>
                    run(item.id, () => change((extra) => client.install(siteId, item.id, extra)))
                  }
                >
                  Install
                </Button>
              )}
            </article>
          ))}
        </div>
      )}
      {catalog && state.tab === 'installed' && (
        <div class="ext-split">
          <div class="ext-grid">
            {shown.map((item) => (
              <article key={item.id}>
                <h3>{item.name}</h3>
                <Badge item={item} />
                <p>{item.summary}</p>
                <Pills item={item} />
                <div class="ext-actions">
                  <Button
                    disabled={!can || busy === item.id}
                    aria-pressed={item.enabled}
                    onClick={() =>
                      run(item.id, () => change((extra) => client.enable(siteId, item.id, !item.enabled, extra)))
                    }
                  >
                    {item.enabled ? 'Disable' : 'Enable'}
                  </Button>
                  <Button onClick={() => dispatch({ type: 'select', id: item.id })}>Settings</Button>
                  <Button
                    disabled={!can || busy === item.id}
                    onClick={() =>
                      run(item.id, async () => {
                        const done = await withApproval('manageSettings', null, (extra) =>
                          client.uninstall(siteId, item.id, extra),
                        );
                        if (done) setCatalog((c) => (c ? { ...c, extensions: markUninstalled(c.extensions, item.id) } : c));
                      })
                    }
                  >
                    Uninstall
                  </Button>
                </div>
              </article>
            ))}
          </div>
          {selected && (
            <ConfigPanel
              key={selected.id}
              item={selected}
              canConfigure={can}
              save={(config) => change((extra) => client.saveConfig(siteId, selected.id, config, extra))}
            />
          )}
        </div>
      )}
      {catalog && state.tab === 'integrations' && (
        <>
          <h2>Content API</h2>
          <p>Connect apps to published content on this host. These read-only endpoints work without an editor session.</p>
          {catalog.integrations.map((row) => (
            <article key={row.id}>
              <h3>{row.name}</h3>
              <p>{row.summary}</p>
              <code>{location.origin + row.path}</code>
            </article>
          ))}
          {['/api/v1/pages', '/api/v1/collections', '/graphql'].map((path) => (
            <article key={path}>
              <code>{location.origin + path}</code>
              <Button
                disabled={busy === 'probe'}
                onClick={() => test(path === '/graphql' ? path + '?query=%7B__typename%7D' : path)}
              >
                Test endpoint
              </Button>
            </article>
          ))}
          {probe && <pre aria-live="polite">{probe}</pre>}
          <article>
            <h3>Permission scopes</h3>
            <ul class="ext-scopes">
              <li>
                <code>render:html</code> — insert markup into published pages
              </li>
              <li>
                <code>seo:meta</code> — head tags and crawl files
              </li>
              <li>
                <code>forms:hook</code> — static form actions
              </li>
              <li>
                <code>analytics:read</code> — export-time content stats
              </li>
            </ul>
          </article>
        </>
      )}
    </section>
  );
}
