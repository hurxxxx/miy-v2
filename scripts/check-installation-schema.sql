-- Run read-only on ONE app database using psql -X -qAt -v ON_ERROR_STOP=1.
-- Supply runtime_role, migration_role and owner_role using -v from the same
-- ready db_resources row. No application rows or migration contents are read.
BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '10s';
WITH roles AS (
    SELECT :'owner_role'::regrole AS owner, :'runtime_role'::regrole AS runtime,
           :'migration_role'::regrole AS migrator
), app_schema AS (
    SELECT oid, nspowner FROM pg_namespace WHERE nspname = 'app'
), tables AS (
    SELECT c.oid, c.relowner, c.relname = '_sqlx_migrations' AS history
    FROM pg_class c JOIN app_schema n ON c.relnamespace = n.oid
    WHERE c.relkind IN ('r', 'p')
), violations AS (
    SELECT
        (NOT EXISTS (
            SELECT FROM app_schema WHERE nspowner = owner
            AND has_schema_privilege(runtime, oid, 'USAGE')
            AND NOT has_schema_privilege(runtime, oid, 'CREATE')
            AND has_schema_privilege(migrator, oid, 'CREATE')
        ))::int AS invalid_app_schema,
        has_schema_privilege(runtime, 'public', 'CREATE')::int AS public_ddl,
        has_database_privilege(runtime, current_database(), 'CREATE')::int AS database_ddl,
        (SELECT count(*) FROM tables WHERE relowner <> owner) AS unexpected_owner,
        (SELECT count(*) FROM tables
         WHERE has_table_privilege(runtime, oid, 'TRUNCATE,TRIGGER,REFERENCES')) AS excessive_rights,
        (SELECT count(*) FROM tables WHERE history AND (
             has_any_column_privilege(runtime, oid, 'SELECT,INSERT,UPDATE')
             OR has_table_privilege(runtime, oid, 'DELETE')
        )) AS history_visible_or_writable,
        (SELECT count(*) FROM (VALUES (runtime), (migrator)) v(roleid) WHERE NOT EXISTS (
            SELECT FROM pg_db_role_setting s
            WHERE s.setdatabase = (SELECT oid FROM pg_database WHERE datname = current_database())
              AND s.setrole = v.roleid AND 'search_path=app' = ANY(s.setconfig)
        )) AS wrong_search_path
    FROM roles
), scope AS (
    SELECT count(*) FILTER (WHERE NOT history) AS app_tables,
           count(*) FILTER (WHERE history) AS history_tables,
           -- An app may intentionally restrict its own business tables.
           count(*) FILTER (WHERE NOT history AND NOT (
               has_table_privilege(runtime, oid, 'SELECT') AND has_table_privilege(runtime, oid, 'INSERT')
               AND has_table_privilege(runtime, oid, 'UPDATE') AND has_table_privilege(runtime, oid, 'DELETE')
           )) AS tables_with_restricted_dml
    FROM tables CROSS JOIN roles
)
SELECT json_build_object(
    'verdict', CASE
        WHEN EXISTS (SELECT FROM jsonb_each_text(to_jsonb(v)) WHERE value::bigint <> 0) THEN 'FAIL'
        ELSE 'PASS' END,
    'scope', row_to_json(s), 'violations', row_to_json(v)
) FROM scope s CROSS JOIN violations v;
COMMIT;
