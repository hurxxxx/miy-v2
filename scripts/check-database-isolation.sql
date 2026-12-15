-- Run with psql -X -qAt -v ON_ERROR_STOP=1 on the Core database of a
-- single-cluster installation. Read only catalog permissions and resource
-- bindings. It never connects to an app database or displays identifiers.
-- Connection limits follow the provisioner in crates/miy/src/worker.rs.
BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '30s';
WITH resources AS (
    SELECT r.id, r.app_id, r.environment, r.installation_id,
           r.runtime_role, r.owner_role, r.migration_role,
           d.oid AS database_oid, d.datdba, d.datallowconn
    FROM db_resources r
    LEFT JOIN pg_database d ON d.datname = r.database_name
    WHERE r.status = 'ready'
), actors AS (
    SELECT r.id, a.kind, p.oid, p.rolcanlogin, p.rolconnlimit,
           (p.rolsuper OR p.rolcreatedb OR p.rolcreaterole
            OR p.rolreplication OR p.rolbypassrls) AS privileged
    FROM resources r
    CROSS JOIN LATERAL (VALUES
        ('runtime', r.runtime_role),
        ('migration', r.migration_role),
        ('owner', r.owner_role)
    ) a(kind, role_name)
    LEFT JOIN pg_roles p ON p.rolname = a.role_name
), connections AS (
    SELECT a.kind, a.id = r.id AS own,
           has_database_privilege(a.oid, r.database_oid, 'CONNECT') AS allowed
    FROM actors a CROSS JOIN resources r
), sessions AS (
    SELECT s.datid = r.database_oid AS own
    FROM pg_stat_activity s
    JOIN actors a ON a.oid = s.usesysid
    JOIN resources r ON a.id = r.id
), other_databases AS (
    -- Include retained databases, infrastructure services and connectable
    -- templates. Core has its own counter in the report.
    SELECT d.oid FROM pg_database d
    WHERE d.datallowconn AND d.datname <> current_database()
      AND NOT EXISTS (SELECT FROM resources r WHERE r.database_oid = d.oid)
), violations AS (
    SELECT
        (SELECT count(*) FROM installations i LEFT JOIN resources r ON r.installation_id = i.id
         WHERE i.db_status = 'ready' AND r.id IS NULL) AS missing_resources,
        (SELECT count(*) FROM resources r LEFT JOIN installations i ON i.id = r.installation_id
         WHERE r.installation_id IS NOT NULL
           AND (r.app_id, r.environment) IS DISTINCT FROM (i.app_id, i.environment)) AS wrong_bindings,
        (SELECT count(*) - count(DISTINCT database_oid) FROM resources) AS missing_or_shared_databases,
        (SELECT count(*) FROM resources WHERE datallowconn IS NOT TRUE) AS unavailable_databases,
        (SELECT count(*) - count(DISTINCT oid) FROM actors) AS missing_or_shared_roles,
        (SELECT count(*) FROM actors WHERE rolcanlogin IS DISTINCT FROM (kind <> 'owner')) AS wrong_login,
        (SELECT count(*) FROM actors WHERE (kind = 'runtime' AND rolconnlimit <> 6)
            OR (kind = 'migration' AND rolconnlimit <> 2)) AS wrong_connection_limits,
        (SELECT count(*) FROM actors WHERE privileged OR EXISTS (
            SELECT FROM pg_roles p WHERE (p.rolsuper OR p.rolcreatedb OR p.rolcreaterole
                OR p.rolreplication OR p.rolbypassrls OR p.rolname IN (
                'pg_read_all_data','pg_write_all_data','pg_read_server_files','pg_write_server_files',
                'pg_execute_server_program','pg_signal_backend','pg_create_subscription'))
            AND pg_has_role(actors.oid, p.oid, 'MEMBER')
        )) AS privileged_roles,
        (SELECT count(*) FROM actors a JOIN resources r USING (id)
         WHERE pg_has_role(a.oid, r.datdba, 'MEMBER')
            OR has_database_privilege(a.oid, r.database_oid, 'CREATE,TEMPORARY')) AS database_admin_access,
        (SELECT count(*) FROM actors a JOIN actors o USING (id)
         WHERE a.kind = 'migration' AND o.kind = 'owner'
           AND pg_has_role(a.oid, o.oid, 'MEMBER') IS NOT TRUE) AS missing_migration_ownership,
        (SELECT count(*) FROM actors a CROSS JOIN actors b
         WHERE (a.id <> b.id OR (a.kind <> b.kind AND (a.kind, b.kind) <> ('migration', 'owner')))
           AND pg_has_role(a.oid, b.oid, 'MEMBER')) AS excessive_memberships,
        (SELECT count(*) FROM actors WHERE has_database_privilege(oid, current_database(), 'CONNECT')) AS core_access,
        (SELECT count(*) FROM actors a CROSS JOIN other_databases d
         WHERE has_database_privilege(a.oid, d.oid, 'CONNECT')) AS other_database_access,
        (SELECT count(*) FROM sessions WHERE own IS NOT TRUE) AS wrong_active_database,
        (SELECT count(*) FROM connections WHERE NOT own AND allowed) AS cross_database_access,
        (SELECT count(*) FROM connections WHERE own AND kind <> 'owner' AND allowed IS NOT TRUE) AS missing_own_access
), scope AS (
    SELECT count(*) AS ready_databases, count(DISTINCT app_id) AS apps,
           count(*) FILTER (WHERE environment = 'dev') AS dev,
           count(*) FILTER (WHERE environment = 'prod') AS prod,
           (SELECT count(*) FROM actors) AS roles,
           (SELECT count(*) FROM sessions) AS observed_sessions,
           (SELECT count(*) FROM other_databases) AS other_connectable_databases,
           (SELECT count(*) FROM connections WHERE NOT own) AS cross_database_pairs
    FROM resources
)
SELECT json_build_object(
    'verdict', CASE
        WHEN EXISTS (SELECT FROM jsonb_each_text(to_jsonb(v)) WHERE value::bigint <> 0) THEN 'FAIL'
        WHEN s.ready_databases < 2 THEN 'NOT_RUN'
        ELSE 'PASS' END,
    'scope', row_to_json(s), 'violations', row_to_json(v)
) FROM scope s CROSS JOIN violations v;
COMMIT;
