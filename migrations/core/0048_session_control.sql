-- A login is bound to the issuing realm and its opaque session, never the
-- browser's assertion about either. Old sessions can still sign out locally.
ALTER TABLE sessions ADD COLUMN sso_key text,
    ADD COLUMN verified_at timestamptz,
    ADD COLUMN last_input_at timestamptz NOT NULL DEFAULT now(),
    ADD COLUMN parent_session uuid REFERENCES sessions(id) ON DELETE CASCADE;
CREATE INDEX sessions_sso ON sessions(sso_key) WHERE sso_key IS NOT NULL;
ALTER TABLE user_switch_codes ADD COLUMN parent_session uuid REFERENCES sessions(id) ON DELETE CASCADE;

CREATE TABLE sso_logout_events (
    event_key text PRIMARY KEY,
    sso_key text,
    user_id text,
    issued_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (num_nonnulls(sso_key,user_id) >= 1)
);
CREATE INDEX sso_logout_key ON sso_logout_events(sso_key);
CREATE INDEX sso_logout_age ON sso_logout_events(received_at);

-- A gateway reference cannot be used as a Core credential. Only digests
-- are stored. A consumed proof must not be usable to link another browser.
CREATE TABLE codex_browser_sessions (
    proof_hash text PRIMARY KEY,
    token_hash text UNIQUE NOT NULL,
    user_id text NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sso_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    last_input_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    revoked_at timestamptz
);
CREATE INDEX codex_sessions_user ON codex_browser_sessions(user_id);
CREATE INDEX codex_sessions_sso ON codex_browser_sessions(sso_key);

-- Keep refusing old offline sessions even when the IdP must be retried.
CREATE TABLE identity_revocations (
    user_id text PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    requested_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    retry_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE FUNCTION expire_personal_credentials() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.browser_login_after IS DISTINCT FROM OLD.browser_login_after
        OR (OLD.enabled AND NOT NEW.enabled) THEN
        DELETE FROM user_switch_codes WHERE impersonator_user_id=NEW.id OR target_user_id=NEW.id;
        DELETE FROM preview_browser_logins WHERE host_user=NEW.id OR session_hash IN (
            SELECT id_hash FROM sessions WHERE user_id=NEW.id OR impersonator_user_id=NEW.id);
        DELETE FROM sessions WHERE user_id=NEW.id OR impersonator_user_id=NEW.id;
        DELETE FROM development_sessions WHERE user_id=NEW.id;
        UPDATE codex_browser_sessions SET revoked_at=clock_timestamp() WHERE user_id=NEW.id AND revoked_at IS NULL;
        UPDATE cli_sessions SET revoked_at=clock_timestamp(),revocation_reason=CASE WHEN NEW.enabled THEN 'account_revoked' ELSE 'user_disabled' END
            WHERE user_id=NEW.id AND revoked_at IS NULL;
        UPDATE delegations SET revoked_at=clock_timestamp() WHERE user_id=NEW.id AND revoked_at IS NULL;
        DELETE FROM cli_tokens WHERE user_id=NEW.id;
        DELETE FROM cli_authorizations WHERE user_id=NEW.id;
        UPDATE cli_device_authorizations SET status='denied'
            WHERE user_id=NEW.id AND status IN ('pending','approved');
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER expire_credentials AFTER UPDATE OF browser_login_after,enabled ON users
    FOR EACH ROW EXECUTE FUNCTION expire_personal_credentials();
