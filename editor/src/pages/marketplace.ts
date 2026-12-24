import { t } from '../words';

export type Category = 'seo' | 'content' | 'publishing' | 'analytics' | 'security';
export type Permission = 'render:html' | 'seo:meta' | 'forms:hook' | 'analytics:read';
export type MarketTab = 'discover' | 'installed' | 'integrations';

export const CATEGORIES: { id: Category | 'all'; label: string }[] = [
  { id: 'all', label: t('pages.marketplace.all') },
  { id: 'seo', label: 'SEO' },
  { id: 'content', label: t('pages.marketplace.content') },
  { id: 'publishing', label: t('pages.marketplace.publishing') },
  { id: 'analytics', label: t('pages.marketplace.analytics') },
  { id: 'security', label: t('pages.marketplace.security') },
];

export const TABS: { id: MarketTab; label: string }[] = [
  { id: 'discover', label: t('pages.marketplace.discover') },
  { id: 'installed', label: t('pages.marketplace.installed') },
  { id: 'integrations', label: t('pages.marketplace.api_integrations') },
];

export const PERMISSIONS: { id: Permission; label: string }[] = [
  { id: 'render:html', label: 'render:html' },
  { id: 'seo:meta', label: 'seo:meta' },
  { id: 'forms:hook', label: 'forms:hook' },
  { id: 'analytics:read', label: 'analytics:read' },
];

export interface SchemaField {
  key: string;
  title: string;
  type: 'string' | 'integer' | 'boolean';
  minimum?: number;
  maximum?: number;
  maxLength?: number;
  description?: string;
  options?: string[];
}

export interface ExtensionItem {
  id: string;
  name: string;
  version: string;
  category: Category;
  summary: string;
  author: string;
  verified: boolean;
  permissions: Permission[];
  configSchema: unknown;
  defaultConfig: Record<string, unknown>;
  installed: boolean;
  enabled: boolean;
  config: Record<string, unknown>;
}

export interface Integration {
  id: string;
  name: string;
  summary: string;
  path: string;
}

export interface Catalog {
  extensions: ExtensionItem[];
  integrations: Integration[];
  canConfigure: boolean;
}

export interface MarketState {
  tab: MarketTab;
  query: string;
  category: Category | 'all';
  selectedId: string | null;
}

export type MarketAction =
  | { type: 'tab'; tab: MarketTab }
  | { type: 'query'; query: string }
  | { type: 'category'; category: Category | 'all' }
  | { type: 'select'; id: string | null };

export const INITIAL: MarketState = {
  tab: 'discover',
  query: '',
  category: 'all',
  selectedId: null,
};

export function reduce(state: MarketState, action: MarketAction): MarketState {
  switch (action.type) {
    case 'tab':
      return { ...state, tab: action.tab, selectedId: action.tab === 'installed' ? state.selectedId : null };
    case 'query':
      return { ...state, query: action.query };
    case 'category':
      return { ...state, category: action.category };
    case 'select':
      return { ...state, selectedId: action.id, tab: 'installed' };
  }
}

export function isCategory(v: unknown): v is Category {
  return v === 'seo' || v === 'content' || v === 'publishing' || v === 'analytics' || v === 'security';
}

export function isPermission(v: unknown): v is Permission {
  return v === 'render:html' || v === 'seo:meta' || v === 'forms:hook' || v === 'analytics:read';
}

export function matches(item: ExtensionItem, query: string, category: Category | 'all'): boolean {
  if (category !== 'all' && item.category !== category) return false;
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return (
    item.name.toLowerCase().includes(q) ||
    item.summary.toLowerCase().includes(q) ||
    item.id.toLowerCase().includes(q) ||
    item.author.toLowerCase().includes(q)
  );
}

export function visible(items: ExtensionItem[], state: MarketState): ExtensionItem[] {
  const pool = state.tab === 'installed' ? items.filter((e) => e.installed) : items;
  return pool.filter((e) => matches(e, state.query, state.tab === 'discover' ? state.category : 'all'));
}

export function official(item: ExtensionItem): boolean {
  return item.verified && item.author === 'Gesso';
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

export function schemaFields(schema: unknown): SchemaField[] {
  if (!isRecord(schema) || !isRecord(schema.properties)) return [];
  const out: SchemaField[] = [];
  for (const key of Object.keys(schema.properties)) {
    const spec = schema.properties[key];
    if (!isRecord(spec)) continue;
    const type = spec.type === 'integer' || spec.type === 'boolean' || spec.type === 'string' ? spec.type : null;
    if (!type) continue;
    const field: SchemaField = {
      key,
      title: typeof spec.title === 'string' && spec.title ? spec.title : key,
      type,
    };
    if (typeof spec.minimum === 'number') field.minimum = spec.minimum;
    if (typeof spec.maximum === 'number') field.maximum = spec.maximum;
    if (typeof spec.maxLength === 'number') field.maxLength = spec.maxLength;
    if (typeof spec.description === 'string') field.description = spec.description;
    if (Array.isArray(spec.enum) && spec.enum.every((x) => typeof x === 'string')) field.options = spec.enum;
    out.push(field);
  }
  return out;
}

export function configValue(config: Record<string, unknown>, field: SchemaField): string | number | boolean {
  const v = Object.hasOwn(config, field.key) ? config[field.key] : undefined;
  if (field.type === 'boolean') return v === true;
  if (field.type === 'integer') return typeof v === 'number' && Number.isFinite(v) ? v : 0;
  return typeof v === 'string' ? v : '';
}

export function isExtensionItem(v: unknown): v is ExtensionItem {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.version === 'string' &&
    isCategory(v.category) &&
    typeof v.summary === 'string' &&
    typeof v.author === 'string' &&
    typeof v.verified === 'boolean' &&
    Array.isArray(v.permissions) &&
    v.permissions.every(isPermission) &&
    isRecord(v.defaultConfig) &&
    isRecord(v.config) &&
    typeof v.installed === 'boolean' &&
    typeof v.enabled === 'boolean'
  );
}

export function isIntegration(v: unknown): v is Integration {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.name === 'string' &&
    typeof v.summary === 'string' &&
    typeof v.path === 'string'
  );
}

export function isCatalog(v: unknown): v is Catalog {
  return (
    isRecord(v) &&
    Array.isArray(v.extensions) &&
    v.extensions.every(isExtensionItem) &&
    Array.isArray(v.integrations) &&
    v.integrations.every(isIntegration) &&
    typeof v.canConfigure === 'boolean'
  );
}
