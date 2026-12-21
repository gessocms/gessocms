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
    label: 'Anthropic',
    default_model: 'claude-haiku-5-5',
    models: [
      { id: 'claude-haiku-5-5', label: 'Claude Haiku 5.5' },
      { id: 'claude-sonnet-5-5', label: 'Claude Sonnet 5.5' },
      { id: 'claude-opus-5-5', label: 'Claude Opus 5.5' },
      { id: 'claude-fable-5-2', label: 'Claude Fable 5.2' },
    ],
  },
  {
    id: 'google',
    label: 'Google',
    default_model: 'gemini-4-neon',
    models: [
      { id: 'gemini-4-neon', label: 'Gemini 4 Neon' },
      { id: 'gemini-4-carbon', label: 'Gemini 4 Carbon' },
      { id: 'gemini-3.8-flash', label: 'Gemini 3.8 Flash' },
    ],
  },
  {
    id: 'mistral',
    label: 'Mistral',
    default_model: 'mistral-small-latest',
    models: [
      { id: 'mistral-small-latest', label: 'Mistral Small' },
      { id: 'mistral-medium-latest', label: 'Mistral Medium' },
      { id: 'mistral-large-latest', label: 'Mistral Large' },
    ],
  },
  {
    id: 'groq',
    label: 'Groq',
    default_model: 'llama-3.3-70b-versatile',
    models: [
      { id: 'llama-3.3-70b-versatile', label: 'Llama 3.3 70B' },
      { id: 'openai/gpt-oss-20b', label: 'GPT-OSS 20B' },
      { id: 'openai/gpt-oss-120b', label: 'GPT-OSS 120B' },
    ],
  },
  {
    id: 'xai',
    label: 'xAI',
    default_model: 'grok-4.7',
    models: [{ id: 'grok-4.7', label: 'Grok 4.7' }],
  },
  {
    id: 'custom',
    label: 'Custom (OpenAI-compatible)',
    default_model: 'llama3.2',
    models: [],
  },
];

export const CUSTOM_MODEL = '__custom__';

export function providerOf(list: ProviderInfo[], id: string): ProviderInfo | undefined {
  return list.find((p) => p.id === id);
}

export function providerLabel(list: ProviderInfo[], id: string | undefined): string {
  return providerOf(list, id ?? '')?.label ?? 'Provider';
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
