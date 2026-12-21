-- Configurable model IDs and an optional custom OpenAI-compatible endpoint.
-- Existing keys keep working; model is backfilled to the current default for
-- that provider. Official providers still require a sealed API key. Custom
-- (Ollama, vLLM, LM Studio) may omit the key.

CREATE TABLE ai_credentials_new (
    user_id     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    provider    TEXT NOT NULL CHECK (provider IN (
                    'openai', 'anthropic', 'google', 'mistral', 'groq', 'xai', 'custom'
                )),
    model       TEXT NOT NULL CHECK (length(model) BETWEEN 1 AND 128),
    base_url    TEXT CHECK (base_url IS NULL OR (length(base_url) BETWEEN 8 AND 512)),
    nonce       BLOB CHECK (nonce IS NULL OR length(nonce) = 12),
    ciphertext  BLOB CHECK (
                    ciphertext IS NULL
                    OR (length(ciphertext) > 16 AND length(ciphertext) <= 512)
                ),
    hint        TEXT NOT NULL CHECK (length(hint) BETWEEN 1 AND 8),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    CHECK (
        (provider = 'custom' AND base_url IS NOT NULL)
        OR (provider <> 'custom' AND base_url IS NULL)
    ),
    CHECK (
        (nonce IS NULL AND ciphertext IS NULL)
        OR (nonce IS NOT NULL AND ciphertext IS NOT NULL)
    ),
    CHECK (
        provider = 'custom' OR (nonce IS NOT NULL AND ciphertext IS NOT NULL)
    )
);

INSERT INTO ai_credentials_new (
    user_id, provider, model, base_url, nonce, ciphertext, hint, created_at, updated_at
)
SELECT
    user_id,
    provider,
    CASE provider
        WHEN 'openai' THEN 'gpt-6.1-terra'
        WHEN 'anthropic' THEN 'claude-haiku-5-5'
        WHEN 'google' THEN 'gemini-4-neon'
        WHEN 'mistral' THEN 'mistral-small-latest'
        WHEN 'groq' THEN 'llama-3.3-70b-versatile'
        WHEN 'xai' THEN 'grok-4.7'
        ELSE 'gpt-6.1-terra'
    END,
    NULL,
    nonce,
    ciphertext,
    hint,
    created_at,
    updated_at
FROM ai_credentials;

DROP TABLE ai_credentials;
ALTER TABLE ai_credentials_new RENAME TO ai_credentials;
