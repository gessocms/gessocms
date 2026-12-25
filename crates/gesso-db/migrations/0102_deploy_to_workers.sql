-- One more host. SQLite changes a CHECK only with a new table.
CREATE TABLE deploy_targets_new (
    kind              TEXT PRIMARY KEY CHECK (kind IN (
                          'cloudflare', 'netlify', 's3', 'webhook', 'workers'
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
    outdated          INTEGER NOT NULL DEFAULT 0 CHECK (outdated IN (0, 1)),
    due_at            INTEGER,
    CHECK ((nonce IS NULL) = (ciphertext IS NULL))
);
INSERT INTO deploy_targets_new
    (kind, config, nonce, ciphertext, hint, auto_deploy, last_status, last_error,
     last_deployed_at, updated_at, outdated, due_at)
SELECT kind, config, nonce, ciphertext, hint, auto_deploy, last_status, last_error,
       last_deployed_at, updated_at, outdated, due_at
FROM deploy_targets;
DROP TABLE deploy_targets;
ALTER TABLE deploy_targets_new RENAME TO deploy_targets;
