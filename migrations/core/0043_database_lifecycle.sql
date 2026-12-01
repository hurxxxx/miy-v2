-- Keep retirement provenance after the live application or its database is gone.
-- The historical UUID and app key are deliberately independent of live foreign keys.
CREATE TABLE database_archives (
    resource_id uuid PRIMARY KEY,
    app_instance_id uuid,
    app_key text NOT NULL,
    environment text NOT NULL CHECK (environment IN ('dev','prod')),
    installation_id uuid,
    database_name text NOT NULL UNIQUE,
    physical_oid bigint,
    state text NOT NULL CHECK (state IN ('capturing','archived','purging','purged','restoring','reactivating','restored')),
    sha256 text CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    login_roles text NOT NULL DEFAULT '' CHECK (login_roles IN ('','m','r','mr')),
    import_sha256 text CHECK (import_sha256 ~ '^[0-9a-f]{64}$'),
    verified_at timestamptz,
    reason text NOT NULL,
    archived_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (database_name = 'miy_app_' || replace(resource_id::text,'-',''))
);
CREATE TABLE database_lifecycle_jobs (
    id uuid PRIMARY KEY,
    actor text NOT NULL REFERENCES users,
    request_id uuid NOT NULL,
    operation text NOT NULL CHECK (operation IN ('archive','verify','restore','purge','delete_app')),
    target uuid NOT NULL,
    snapshot text NOT NULL,
    reason text NOT NULL,
    state text NOT NULL DEFAULT 'queued' CHECK (state IN ('queued','running','succeeded','failed')),
    error_code text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE(actor,request_id)
);
CREATE UNIQUE INDEX database_lifecycle_one_operation ON database_lifecycle_jobs(target)
    WHERE state IN ('queued','running');
ALTER TABLE database_lifecycle_jobs ADD COLUMN checked boolean NOT NULL DEFAULT false;
ALTER TABLE database_archives ADD COLUMN operation_job uuid REFERENCES database_lifecycle_jobs;
CREATE TABLE retired_app_instances (
    id uuid PRIMARY KEY,
    app_key text NOT NULL,
    owner_subject text NOT NULL,
    deleted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    job_id uuid NOT NULL REFERENCES database_lifecycle_jobs,
    storage_cleanup jsonb NOT NULL DEFAULT '{}'
);

CREATE INDEX retired_app_owner_key ON retired_app_instances(owner_subject,app_key,deleted_at DESC,id DESC);

CREATE VIEW admin_database_inventory AS
WITH physical AS (
    SELECT substr(datname,9)::uuid resource_id, datname, oid::bigint physical_oid
      FROM pg_catalog.pg_database WHERE datname ~ '^miy_app_[0-9a-f]{32}$'
), targets AS (
    SELECT id AS id FROM db_resources UNION SELECT resource_id FROM database_archives UNION SELECT resource_id FROM physical
)
SELECT t.id, COALESCE(a.app_instance_id,h.app_instance_id) AS app_instance_id,
       COALESCE(a.app_key,h.app_key) AS app_key, r.app_id AS internal_app,
       COALESCE(r.environment,h.environment) AS environment, COALESCE(r.installation_id,h.installation_id) AS installation_id,
       p.physical_oid, h.physical_oid AS archive_oid, h.login_roles, h.sha256, h.verified_at, h.state AS archive_state,
       CASE
         WHEN r.id IS NOT NULL AND (r.database_name <> 'miy_app_' || replace(t.id::text,'-','')
            OR r.owner_role <> 'miy_o_' || replace(t.id::text,'-','')
            OR r.runtime_role <> 'miy_r_' || replace(t.id::text,'-','')
            OR r.migration_role <> 'miy_m_' || replace(t.id::text,'-','')
            OR (r.installation_id IS NOT NULL AND (i.app_id,i.environment) IS DISTINCT FROM (r.app_id,r.environment)))
              THEN 'mismatch'
         WHEN h.resource_id IS NOT NULL AND r.id IS NOT NULL AND (h.app_instance_id IS DISTINCT FROM a.app_instance_id OR h.environment<>r.environment) THEN 'mismatch'
         WHEN h.state IN ('archived','restored') AND p.physical_oid IS NULL AND h.sha256 IS NOT NULL THEN 'archive_only'
         WHEN h.state IN ('archived','capturing','reactivating','restored') AND p.physical_oid IS DISTINCT FROM h.physical_oid THEN 'mismatch'
         WHEN h.state='purging' AND p.physical_oid IS NOT NULL AND p.physical_oid IS DISTINCT FROM h.physical_oid THEN 'mismatch'
         WHEN h.state IN ('purging','restoring','reactivating','capturing') THEN h.state
         WHEN h.state='purged' AND p.resource_id IS NULL THEN 'purged'
         WHEN h.state='purged' AND p.resource_id IS NOT NULL THEN 'mismatch'
         WHEN h.state='archived' AND p.physical_oid=h.physical_oid THEN 'archived'
         WHEN h.state='archived' THEN 'mismatch'
         WHEN r.id IS NULL THEN 'untracked'
         WHEN p.resource_id IS NULL THEN CASE WHEN r.status='ready' THEN 'missing' ELSE r.status END
         WHEN r.status <> 'ready' THEN r.status
         WHEN i.runtime_status='removed' THEN 'retained'
         WHEN r.installation_id IS NULL THEN 'development'
         ELSE 'installed' END AS classification,
       i.runtime_status, r.schema_generation, h.reason, h.archived_at
FROM targets t LEFT JOIN db_resources r ON r.id=t.id LEFT JOIN apps a ON a.id=r.app_id
LEFT JOIN installations i ON i.id=r.installation_id LEFT JOIN database_archives h ON h.resource_id=t.id
LEFT JOIN physical p ON p.resource_id=t.id;
