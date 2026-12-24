-- Every session a provider started used to count as one with a second step. For
-- those that exist nobody knows, so they do not, and neither does what somebody
-- made who has no second step of their own. Only a role that needs one notices.
UPDATE sessions SET strong = 0 WHERE method = 'sso';
UPDATE ai_connections SET strong = 0
    WHERE user_id IN (SELECT user_id FROM sso_identities)
      AND user_id NOT IN (SELECT user_id FROM passkeys)
      AND user_id NOT IN (SELECT user_id FROM two_factor WHERE enabled_at IS NOT NULL);
UPDATE ai_codes SET strong = 0
    WHERE user_id IN (SELECT user_id FROM sso_identities)
      AND user_id NOT IN (SELECT user_id FROM passkeys)
      AND user_id NOT IN (SELECT user_id FROM two_factor WHERE enabled_at IS NOT NULL);
