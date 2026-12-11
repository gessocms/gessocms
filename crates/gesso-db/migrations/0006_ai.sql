-- AI credentials and prompt history (issue #11).
-- The API key is stored only as an AEAD ciphertext. The hint is a short
-- non-secret tail so the editor can show that a key is set.

CREATE TABLE ai_credentials (
    user_id     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    provider    TEXT NOT NULL CHECK (provider IN (
                    'openai', 'anthropic', 'google', 'mistral', 'groq', 'xai'
                )),
    nonce       BLOB NOT NULL CHECK (length(nonce) = 12),
    ciphertext  BLOB NOT NULL CHECK (length(ciphertext) > 16 AND length(ciphertext) <= 512),
    hint        TEXT NOT NULL CHECK (length(hint) BETWEEN 1 AND 8),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE ai_prompts (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    site_id     TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    page_id     TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    created_at  INTEGER NOT NULL
);

CREATE INDEX ai_prompts_user_page_idx
    ON ai_prompts (user_id, page_id, created_at DESC, id DESC);
