-- Opaque single-use form state. Never retain input, app data or bearer tokens.
CREATE TABLE agent_confirmations (
    state_hash text PRIMARY KEY,
    binding_hash text NOT NULL,
    preview_hash text NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX agent_confirmations_expiry ON agent_confirmations(expires_at);
