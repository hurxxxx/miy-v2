-- Only verified build contracts and audit metadata belong in Core.
-- Business records and file versions are owned by each installation.
ALTER TABLE app_builds ADD COLUMN business_contract jsonb;
ALTER TABLE releases ADD COLUMN business_contract jsonb;
ALTER TABLE releases ADD COLUMN inventory_failed_at timestamptz;

CREATE TABLE business_connections (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    installation_id uuid NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    environment text NOT NULL CHECK(environment IN ('dev','prod')),
    resource text NOT NULL,
    contract_hash text NOT NULL CHECK(length(contract_hash)=64),
    channel text NOT NULL CHECK(channel IN ('workspace','app','agent','local','service')),
    -- workspace: *; app: immutable instance UUID; agent/service: OAuth azp; local: miy-cli
    client text NOT NULL,
    service_subject text,
    label text NOT NULL,
    operations text[] NOT NULL CHECK(cardinality(operations)>0),
    fields text[] NOT NULL CHECK(cardinality(fields)>0),
    record_ids uuid[] NOT NULL DEFAULT '{}',
    subscribe boolean NOT NULL DEFAULT false,
    approved_by text NOT NULL REFERENCES users(id),
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz,
    revoked_at timestamptz,
    CHECK((channel='service')=(service_subject IS NOT NULL)),
    CHECK(channel!='workspace' OR (client='*' AND operations <@ ARRAY['get','search','history','files']::text[]))
);
CREATE INDEX business_bindings ON business_connections(installation_id,resource,channel,client) WHERE revoked_at IS NULL;
CREATE UNIQUE INDEX business_unique_grant ON business_connections(installation_id,resource,channel,client)
    WHERE revoked_at IS NULL;

CREATE TABLE business_user_links (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    connection_id uuid NOT NULL REFERENCES business_connections(id) ON DELETE CASCADE,
    user_id text NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    cli_session uuid REFERENCES cli_sessions(id) ON DELETE CASCADE,
    operations text[] NOT NULL CHECK(cardinality(operations)>0),
    fields text[] NOT NULL CHECK(cardinality(fields)>0),
    linked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    revoked_at timestamptz,
    UNIQUE NULLS NOT DISTINCT (connection_id,user_id,cli_session)
);
CREATE FUNCTION revoke_personal_business() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.browser_login_after IS DISTINCT FROM OLD.browser_login_after OR (OLD.enabled AND NOT NEW.enabled) THEN
        UPDATE business_user_links SET revoked_at=clock_timestamp() WHERE user_id=NEW.id AND revoked_at IS NULL;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER end_business_links AFTER UPDATE OF browser_login_after,enabled ON users
    FOR EACH ROW EXECUTE FUNCTION revoke_personal_business();

CREATE TABLE business_changes (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    connection_id uuid NOT NULL REFERENCES business_connections(id) ON DELETE CASCADE,
    actor text NOT NULL, caller text NOT NULL,
    release_id uuid NOT NULL REFERENCES releases(id) ON DELETE CASCADE,
    operation text NOT NULL, request_id uuid NOT NULL, input_hash text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL DEFAULT clock_timestamp()+interval '5 minutes',
    UNIQUE(connection_id,actor,caller,request_id)
);
CREATE TABLE business_access (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    connection_id uuid REFERENCES business_connections(id) ON DELETE SET NULL,
    installation_id uuid NOT NULL,
    actor text NOT NULL, channel text NOT NULL, client text NOT NULL,
    resource text NOT NULL, operation text NOT NULL,
    outcome text NOT NULL DEFAULT 'pending',
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX business_access_actor ON business_access(actor,created_at DESC);
CREATE INDEX business_access_connection ON business_access(connection_id,created_at DESC);

-- Delivery receipts and backoff only. The transactional outbox in the
-- producer and the consumer's inbox own the actual events.
CREATE TABLE business_delivery (
    installation_id uuid NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    event_id uuid NOT NULL, connection_id uuid NOT NULL REFERENCES business_connections(id) ON DELETE CASCADE,
    attempts integer NOT NULL DEFAULT 0,
    retry_at timestamptz, delivered_at timestamptz,
    PRIMARY KEY(installation_id,event_id,connection_id)
);

CREATE INDEX business_retry_status ON business_delivery(connection_id,retry_at) WHERE delivered_at IS NULL;
CREATE INDEX business_pending_expiry ON business_changes(expires_at);
CREATE INDEX business_access_time ON business_access(created_at DESC);

-- A machine principal never masquerades as the approving person. The
-- owning installation still pays its normal storage quota and uses its
-- existing disk shards, verification, retention and sweep machinery.
ALTER TABLE app_files ALTER COLUMN created_by DROP NOT NULL,
    ADD COLUMN business_actor text,
    ADD COLUMN business_connection uuid REFERENCES business_connections(id),
    ADD COLUMN business_release uuid REFERENCES releases(id),
    ADD COLUMN business_resource text,
    ADD COLUMN business_record uuid,
    ADD COLUMN business_revision bigint,
    ADD COLUMN business_change uuid,
    ADD COLUMN business_caller text,
    ADD CONSTRAINT app_file_authority CHECK (
        (created_by IS NOT NULL AND business_actor IS NULL AND business_connection IS NULL)
        OR (created_by IS NULL AND business_actor IS NOT NULL AND business_connection IS NOT NULL AND business_release IS NOT NULL
            AND business_resource IS NOT NULL AND business_record IS NOT NULL AND business_revision>0 AND business_caller IS NOT NULL)
    );
CREATE INDEX business_assets ON app_files(installation_id,business_resource,business_record) WHERE business_actor IS NOT NULL;
CREATE TABLE business_downloads (
    ticket uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    connection_id uuid NOT NULL REFERENCES business_connections(id) ON DELETE CASCADE,
    link_id uuid, actor text NOT NULL, caller text NOT NULL,
    release_id uuid NOT NULL REFERENCES releases(id) ON DELETE CASCADE,
    record_id uuid NOT NULL, version bigint NOT NULL,
    file_id uuid NOT NULL REFERENCES app_files(id) ON DELETE CASCADE,
    browser_context jsonb,
    expires_at timestamptz NOT NULL DEFAULT clock_timestamp()+interval '2 minutes'
);
