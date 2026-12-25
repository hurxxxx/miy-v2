-- A delayed provider logout must not revoke a later sign-in with the same
-- sid. The creation time of a local binding is not proof of authentication.
-- Existing bindings have no such proof and are revoked on a matching logout.
ALTER TABLE codex_browser_sessions ADD COLUMN verified_at timestamptz;
