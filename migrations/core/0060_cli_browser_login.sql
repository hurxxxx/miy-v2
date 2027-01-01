-- CLI login through the user's own browser: an authorization code returned to
-- a loopback address (RFC 8252) and bound to the starting process by PKCE S256.
-- Separate from cli_device_authorizations on purpose. These rows hold no polling
-- secret, so approval alone never gives a session to whoever started the request.
CREATE TABLE cli_browser_authorizations (
    id uuid PRIMARY KEY,
    client_id uuid NOT NULL,
    client_name text NOT NULL CHECK (length(client_name) BETWEEN 1 AND 80),
    redirect_uri text NOT NULL,
    state text NOT NULL,
    code_challenge text NOT NULL,
    user_id text REFERENCES users,
    -- The console identity check that approved this request (see 0059).
    verified_at timestamptz,
    status text NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending','approved','denied','consumed')),
    code_hash text UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    -- Approval shortens this to the lifetime of the one-time code.
    expires_at timestamptz NOT NULL DEFAULT now() + interval '5 minutes',
    CHECK (status NOT IN ('approved','consumed') OR (user_id IS NOT NULL AND code_hash IS NOT NULL)),
    CHECK (expires_at > created_at AND expires_at <= created_at + interval '5 minutes')
);
CREATE INDEX cli_browser_expiry ON cli_browser_authorizations(expires_at);

-- The same events that end a person's other CLI credentials end an approved code.
CREATE FUNCTION deny_cli_browser_authorizations() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.browser_login_after IS DISTINCT FROM OLD.browser_login_after
        OR (OLD.enabled AND NOT NEW.enabled) THEN
        UPDATE cli_browser_authorizations SET status='denied'
         WHERE user_id=NEW.id AND status='approved';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER users_deny_cli_browser
AFTER UPDATE OF browser_login_after,enabled ON users FOR EACH ROW
EXECUTE FUNCTION deny_cli_browser_authorizations();
