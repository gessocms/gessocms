import { describe, expect, it } from 'vitest';
import { CUSTOM_MODEL, isPreset, modelOk, PROVIDERS, providerLabel } from './models';

describe('AI model catalog', () => {
  it('labels known providers and treats unknown models as custom', () => {
    expect(providerLabel(PROVIDERS, 'openai')).toBe('OpenAI');
    expect(providerLabel(PROVIDERS, 'custom')).toBe('Custom (OpenAI-compatible)');
    expect(providerLabel(PROVIDERS, 'nope')).toBe('Provider');
    expect(isPreset(PROVIDERS, 'openai', 'gpt-6.1-terra')).toBe(true);
    expect(isPreset(PROVIDERS, 'openai', 'my-finetune')).toBe(false);
    expect(CUSTOM_MODEL).toBe('__custom__');
  });

  it('accepts token-like IDs and rejects path tricks', () => {
    expect(modelOk('openai', 'gpt-6.1-terra')).toBe(true);
    expect(modelOk('groq', 'openai/gpt-oss-20b')).toBe(true);
    expect(modelOk('google', 'gemini-4-neon')).toBe(true);
    expect(modelOk('google', 'gemini/4')).toBe(false);
    expect(modelOk('openai', 'has space')).toBe(false);
    expect(modelOk('openai', '../secret')).toBe(false);
    expect(modelOk('openai', '')).toBe(false);
  });
});
