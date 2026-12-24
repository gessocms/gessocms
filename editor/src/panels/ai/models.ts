import { t } from '../../words';

export interface ModelPreset {
  id: string;
  label: string;
}

export interface ProviderInfo {
  id: string;
  label: string;
  default_model: string;
  models: ModelPreset[];
}

/** Fallback catalog used until GET /ai/key returns the server list. */
export const PROVIDERS: ProviderInfo[] = [
  {
    id: 'openai',
    label: 'OpenAI',
    default_model: 'gpt-6.1-terra',
    models: [
      { id: 'gpt-6-luna', label: 'GPT-6 Luna' },
      { id: 'gpt-6.1-terra', label: 'GPT-6.1 Terra' },
      { id: 'gpt-6.2-sol', label: 'GPT-6.2 Sol' },
      { id: 'gpt-6.3-astra', label: 'GPT-6.3 Astra' },
    ],
  },
  {
    id: 'anthropic',
    label: t('panels.ai.models.anthropic'),
    default_model: 'claude-haiku-5-5',
    models: [
      { id: 'claude-haiku-5-5', label: t('panels.ai.models.claude_haiku_55') },
      { id: 'claude-sonnet-5-5', label: t('panels.ai.models.claude_sonnet_55') },
      { id: 'claude-opus-5-5', label: t('panels.ai.models.claude_opus_55') },
      { id: 'claude-fable-5-2', label: t('panels.ai.models.claude_fable_52') },
    ],
  },
  {
    id: 'google',
    label: t('panels.ai.models.google'),
    default_model: 'gemini-4-neon',
    models: [
      { id: 'gemini-4-neon', label: t('panels.ai.models.gemini_4_neon') },
      { id: 'gemini-4-carbon', label: t('panels.ai.models.gemini_4_carbon') },
      { id: 'gemini-3.8-flash', label: t('panels.ai.models.gemini_38_flash') },
    ],
  },
  {
    id: 'mistral',
    label: t('panels.ai.models.mistral'),
    default_model: 'mistral-small-latest',
    models: [
      { id: 'mistral-small-latest', label: t('panels.ai.models.mistral_small') },
      { id: 'mistral-medium-latest', label: t('panels.ai.models.mistral_medium') },
      { id: 'mistral-large-latest', label: t('panels.ai.models.mistral_large') },
    ],
  },
  {
    id: 'groq',
    label: t('panels.ai.models.groq'),
    default_model: 'llama-3.3-70b-versatile',
    models: [
      { id: 'llama-3.3-70b-versatile', label: t('panels.ai.models.llama_33_70b') },
      { id: 'openai/gpt-oss-20b', label: t('panels.ai.models.gpt_oss_20b') },
      { id: 'openai/gpt-oss-120b', label: t('panels.ai.models.gpt_oss_120b') },
    ],
  },
  {
    id: 'xai',
    label: 'xAI',
    default_model: 'grok-4.7',
    models: [{ id: 'grok-4.7', label: t('panels.ai.models.grok_47') }],
  },
  {
    id: 'custom',
    label: t('panels.ai.models.custom_openai_compatible'),
    default_model: 'llama3.2',
    models: [],
  },
];

export const CUSTOM_MODEL = '__custom__';

export function providerOf(list: ProviderInfo[], id: string): ProviderInfo | undefined {
  return list.find((p) => p.id === id);
}

export function providerLabel(list: ProviderInfo[], id: string | undefined): string {
  return providerOf(list, id ?? '')?.label ?? t('panels.ai.models.provider');
}

export function isPreset(list: ProviderInfo[], provider: string, model: string): boolean {
  return !!providerOf(list, provider)?.models.some((m) => m.id === model);
}

/** Same shape the server accepts: token-like, no path traversal. */
export function modelOk(provider: string, model: string): boolean {
  if (model.length < 1 || model.length > 128) return false;
  if (model.includes('..') || model.startsWith('/') || model.endsWith('/')) return false;
  if (!/^[A-Za-z0-9._/:-]+$/.test(model)) return false;
  if (provider === 'google') return /^[A-Za-z0-9._-]+$/.test(model);
  return true;
}
