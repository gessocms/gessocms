import { useEffect, useMemo, useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, startAgain, useLoaded, useScreen } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { useFieldErrors, type FieldErrors } from '../ui/fieldErrors';
import { differs, mayLeave, useUnsaved } from '../ui/unsaved';
import { list } from './addonFilesApi';
import { withApproval, type Send } from './approvals';
import {
  createHttpExtensions,
  markUninstalled,
  replaceItem,
  type ExtensionsApi,
  type FieldError,
} from './extensionsApi';
import {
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
import { SearchFile } from './SearchFile';
import { tabLabel, tabUrl } from './settingsTabs';
import { collectionsChanged } from '../collections/changed';
import { deskChanged } from './deskChanged';
import { follow } from '../ui/route';
import './extensions.css';
import { t } from '../words';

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

function loadFiles(): Promise<typeof import('./AddonFiles')> {
  const url = './addonFiles.js';
  return import.meta.env.DEV ? import('./AddonFiles') : import(/* @vite-ignore */ url);
}

function Others({ siteId, writer }: { siteId: string; writer: boolean }) {
  const { screen, failed } = useScreen(loadFiles);
  if (screen) return <screen.AddonFiles siteId={siteId} writer={writer} />;
  return failed ? <LoadError retry={startAgain}>{t('pages.Extensions.couldnt_load_extensions')}</LoadError> : <Skeleton label={t('pages.Extensions.loading')} />;
}

/** The add-ons that other people made are installed too. They have a tab of their own. */
export function AlsoInstalled({ siteId, alone, open }: { siteId: string; alone: boolean; open: () => void }) {
  const { value, error, reload } = useLoaded((signal) => list(siteId, signal), [siteId]);
  if (error) return <LoadError retry={reload}>{t('pages.Extensions.couldnt_load_extensions')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.Extensions.loading')} />;
  if (!value.addons.length) return alone ? <p>{t('pages.Extensions.nothing_installed_yet')}</p> : null;
  return (
    <article class="ext-also">
      <h2>{t('pages.marketplace.others')}</h2>
      <p>{value.addons.map(({ name }) => name).join(', ')}</p>
      <Button onClick={open}>{t('pages.Extensions.show_from_others')}</Button>
    </article>
  );
}

/** What an add-on is for. The server knows five kinds. */
const FOR: Record<string, string> = {
  seo: t('pages.Extensions.for_search_engines'),
  content: t('pages.Extensions.for_content'),
  publishing: t('pages.Extensions.for_publishing'),
  analytics: t('pages.Extensions.for_numbers'),
  security: t('pages.Extensions.for_security'),
};

function Badge({ item }: { item: ExtensionItem }) {
  return (
    <div class="ext-meta">
      {item.verified && <span class="ext-badge ext-badge-on">{t('pages.Extensions.verified')}</span>}
      {official(item) && <span class="ext-badge">{t('pages.Extensions.official')}</span>}
      <span class="ext-badge">{FOR[item.category] ?? item.category}</span>
      <span class="ext-badge">v{item.version}</span>
    </div>
  );
}

/** Those that have a screen of their own, where work with them begins. */
const opens = (item: ExtensionItem) => ['locations', 'brand'].includes(item.id) && item.enabled;

/** What an add-on may do, in words. */
const MAY: Record<string, string> = {
  'render:html': t('pages.Extensions.insert_markup_into_published_pages'),
  'seo:meta': t('pages.Extensions.head_tags_and_crawl_files'),
  'forms:hook': t('pages.Extensions.static_form_actions'),
  'analytics:read': t('pages.Extensions.export_time_content_stats'),
};

/** The addresses below one, to try out. `ask` is what makes them answer. */
const ADDRESSES: Record<string, { path: string; ask?: string }[]> = {
  '/api/v1': [{ path: '/api/v1/pages' }, { path: '/api/v1/collections' }],
  '/graphql': [{ path: '/graphql', ask: '?query=%7B__typename%7D' }],
};

function Pills({ item }: { item: ExtensionItem }) {
  // Those that come with Gesso do what they say. What they may do is of interest where somebody else wrote them.
  if (official(item)) return null;
  return (
    <div class="ext-pills">
      {item.permissions.map((p) => (
        <span key={p}>{MAY[p] ?? p}</span>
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
        <h2>{t('pages.Extensions.configure')}</h2>
        <p>{t('pages.Extensions.install_this_extension_to_edit')}</p>
      </aside>
    );
  }
  if (fields.length === 0) {
    return (
      <aside class="ext-config">
        <h2>{item.name}</h2>
        <p>{t('pages.Extensions.no_settings')}</p>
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
        {t('pages.Extensions.save')}
      </Button>
    </form>
  );
}

export function Extensions({
  tab,
  siteId,
  writer,
  api,
}: {
  tab: string;
  siteId: string;
  writer: boolean;
  api?: ExtensionsApi;
}) {
  const outside = tab === 'Integrations';
  const client = useMemo(() => api ?? createHttpExtensions(), [api]);
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [state, setState] = useState({ ...INITIAL, tab: fromWorkspace(tab) });
  const dispatch = (action: Parameters<typeof reduce>[1]) => {
    // Another tab or extension replaces the open settings.
    if (action.type !== 'query' && !mayLeave()) return;
    setState((s) => reduce(s, action));
  };
  const [loadErr, setLoadErr] = useState(false);
  const [attempt, load] = useState(0);
  const [actionErr, setActionErr] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [probe, setProbe] = useState<{ path: string; answer: string }>();

  useEffect(() => {
    dispatch({ type: 'tab', tab: fromWorkspace(tab) });
  }, [tab]);

  useEffect(() => {
    let live = true;
    setLoadErr(false);
    client
      .list(siteId)
      .then((c) => {
        if (live) setCatalog(c);
      })
      .catch(() => {
        if (live) setLoadErr(true);
      });
    return () => {
      live = false;
    };
  }, [client, siteId, attempt]);

  const items = catalog?.extensions ?? [];
  const shown = useMemo(() => visible(items, state), [items, state]);
  const selected = items.find((e) => e.id === state.selectedId) ?? shown.find((e) => schemaFields(e.configSchema).length) ?? null;
  const can = writer && catalog?.canConfigure === true;

  const run = (id: string, fn: () => Promise<void>) => {
    if (busy) return;
    setBusy(id);
    setActionErr(null);
    fn()
      .catch((e) => setActionErr(err(e)?.message ?? t('pages.Extensions.request_failed')))
      .finally(() => setBusy(null));
  };

  /** The menu shows what an add-on brings. */
  const menuChanged = () => { collectionsChanged(); deskChanged(); };

  // Extensions change every published page at once.
  const change = async (send: Send<ExtensionItem>) => {
    const done = await withApproval('manageSettings', null, send);
    if (!done) return;
    setCatalog((c) => (c ? { ...c, extensions: replaceItem(c.extensions, done.value) } : c));
    menuChanged();
  };

  async function test(path: string, ask: string) {
    setBusy('probe');
    try {
      const res = await fetch(path + ask, { credentials: 'omit' });
      if (!res.ok) throw Error();
      setProbe({ path, answer: JSON.stringify(await res.json(), null, 2).slice(0, 4000) });
    } catch {
      setProbe({ path, answer: t('pages.Extensions.endpoint_unavailable_check_the_public') });
    } finally {
      setBusy(null);
    }
  }

  const view = (
    <section class="extension-view">
      {!outside && <div class="ext-tools">
        <div class="view-toggle" role="group" aria-label={tabLabel('Marketplace')}>
          {TABS.map(({ id, label }) => (
            <button key={id} type="button" aria-pressed={state.tab === id} onClick={() => dispatch({ type: 'tab', tab: id })}>{label}</button>
          ))}
        </div>
        {state.tab !== 'others' && <Input type="search" placeholder={t('pages.Extensions.search')} value={state.query} aria-label={t('pages.Extensions.search_extensions')}
          onInput={(e) => dispatch({ type: 'query', query: e.currentTarget.value })} />}
      </div>}
      {state.tab === 'others' && <Others key={siteId} siteId={siteId} writer={writer} />}
      {state.tab !== 'others' && loadErr && <LoadError retry={() => load((n) => n + 1)}>{t('pages.Extensions.couldnt_load_extensions')}</LoadError>}
      {actionErr && <Problem>{actionErr}</Problem>}
      {state.tab !== 'others' && !loadErr && !catalog && <Skeleton label={t('pages.Extensions.loading')} />}
      {catalog && state.tab !== 'integrations' && state.tab !== 'others' && shown.length === 0 && (state.query || state.tab === 'discover') && (
        <p>{t('pages.Extensions.no_extensions_match')}</p>
      )}
      {catalog && state.tab === 'installed' && !state.query && (
        <AlsoInstalled key={siteId} siteId={siteId} alone={!shown.length} open={() => dispatch({ type: 'tab', tab: 'others' })} />
      )}
      {catalog && state.tab === 'discover' && (
        <div class="ext-grid">
          {shown.map((item) => (
            <article key={item.id}>
              <h2>{item.name}</h2>
              <Badge item={item} />
              <p>{item.summary}</p>
              <Pills item={item} />
              {opens(item) ? <a class="g-button" href={tabUrl('Locations')} onClick={follow}>{t('locations.Changes.open')}</a> : item.installed && !schemaFields(item.configSchema).length ? (
                <p>{t('pages.marketplace.installed')}</p>
              ) : item.installed ? (
                <Button disabled={!can || busy === item.id} onClick={() => dispatch({ type: 'select', id: item.id })}>
                  {t('pages.Extensions.configure')}
                </Button>
              ) : (
                <Button
                  disabled={!can || busy === item.id}
                  onClick={() =>
                    run(item.id, () => change((extra) => client.install(siteId, item.id, extra)))
                  }
                >
                  {t('pages.Extensions.install')}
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
                <h2>{item.name}</h2>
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
                    {item.enabled ? t('pages.Extensions.disable') : t('pages.Extensions.enable')}
                  </Button>
                  {opens(item) && <a class="g-button" href={tabUrl('Locations')} onClick={follow}>{t('locations.Changes.open')}</a>}
                  {schemaFields(item.configSchema).length > 0 && <Button onClick={() => dispatch({ type: 'select', id: item.id })}>{t('pages.Extensions.settings')}</Button>}
                  <Button
                    disabled={!can || busy === item.id}
                    onClick={() =>
                      run(item.id, async () => {
                        const done = await withApproval('manageSettings', null, (extra) =>
                          client.uninstall(siteId, item.id, extra),
                        );
                        if (done) menuChanged();
                        if (done) setCatalog((c) => (c ? { ...c, extensions: markUninstalled(c.extensions, item.id) } : c));
                      })
                    }
                  >
                    {t('pages.Extensions.uninstall')}
                  </Button>
                </div>
              </article>
            ))}
          </div>
          {selected && schemaFields(selected.configSchema).length > 0 && (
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
          <p class="ext-about">{t('pages.Extensions.connect_apps_to_published_content')}</p>
          {catalog.integrations.map((row) => (
            <article key={row.id}>
              <h2>{row.name}</h2>
              <p>{row.summary}</p>
              {(ADDRESSES[row.path] ?? [{ path: row.path }]).map(({ path, ask = '' }) => (
                <div class="ext-address" key={path}>
                  <code>{location.origin + path}</code>
                  <Button disabled={busy === 'probe'} aria-label={t('pages.Extensions.test_of', { path })} onClick={() => test(path, ask)}>
                    {t('pages.Extensions.test_endpoint')}
                  </Button>
                  {probe?.path === path && <pre role="status">{probe.answer}</pre>}
                </div>
              ))}
            </article>
          ))}
          <SearchFile siteId={siteId} />
        </>
      )}
    </section>
  );
  return outside ? <Screen form>{view}</Screen> : view;
}
