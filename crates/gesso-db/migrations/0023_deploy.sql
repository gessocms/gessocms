-- Owner-configured static deploy adapters. Secrets (API tokens, access keys)
-- are stored only as AEAD ciphertext, the same pattern as AI keys.

CREATE TABLE deploy_targets (
    kind              TEXT PRIMARY KEY CHECK (kind IN (
                          'cloudflare', 'netlify', 's3', 'webhook'
                      )),
    config            TEXT NOT NULL CHECK (
                          json_valid(config) AND json_type(config) = 'object'
                      ),
    nonce             BLOB CHECK (nonce IS NULL OR length(nonce) = 12),
    ciphertext        BLOB CHECK (
                          ciphertext IS NULL
                          OR (length(ciphertext) > 16 AND length(ciphertext) <= 2048)
                      ),
    hint              TEXT CHECK (hint IS NULL OR length(hint) BETWEEN 1 AND 8),
    auto_deploy       INTEGER NOT NULL CHECK (auto_deploy IN (0, 1)),
    last_status       TEXT CHECK (
                          last_status IS NULL
                          OR last_status IN ('success', 'failed', 'running')
                      ),
    last_error        TEXT CHECK (last_error IS NULL OR length(last_error) <= 400),
    last_deployed_at  INTEGER,
    updated_at        INTEGER NOT NULL,
    CHECK ((nonce IS NULL) = (ciphertext IS NULL))
);
