-- Shared APIs will be implemented by the owning application. An installation
-- already using the record model needs a site-specific migration before this
-- change. Do not silently delete grants, pending work or file ownership.
LOCK TABLE business_connections, business_user_links, business_changes,
    business_access, business_delivery, business_downloads, app_files,
    app_builds, releases IN ACCESS EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (SELECT FROM business_connections)
       OR EXISTS (SELECT FROM business_user_links)
       OR EXISTS (SELECT FROM business_changes)
       OR EXISTS (SELECT FROM business_access)
       OR EXISTS (SELECT FROM business_delivery)
       OR EXISTS (SELECT FROM business_downloads)
       OR EXISTS (SELECT FROM app_files WHERE created_by IS NULL
            OR business_actor IS NOT NULL OR business_connection IS NOT NULL
            OR business_release IS NOT NULL OR business_resource IS NOT NULL
            OR business_record IS NOT NULL OR business_revision IS NOT NULL
            OR business_change IS NOT NULL OR business_caller IS NOT NULL)
       OR EXISTS (SELECT FROM app_builds WHERE business_contract->'model' IS DISTINCT FROM 'null'::jsonb
            AND business_contract->'model' IS NOT NULL)
       OR EXISTS (SELECT FROM releases WHERE business_contract->'model' IS DISTINCT FROM 'null'::jsonb
            AND business_contract->'model' IS NOT NULL)
    THEN
        RAISE EXCEPTION 'record_model_in_use: migrate existing data and approvals before upgrading';
    END IF;
END $$;

DROP TRIGGER end_business_links ON users;
DROP FUNCTION revoke_personal_business();
DROP TABLE business_downloads, business_delivery, business_changes, business_access, business_user_links;
ALTER TABLE app_files DROP CONSTRAINT app_file_authority, ALTER COLUMN created_by SET NOT NULL,
    DROP COLUMN business_actor, DROP COLUMN business_connection,
    DROP COLUMN business_release, DROP COLUMN business_resource,
    DROP COLUMN business_record, DROP COLUMN business_revision,
    DROP COLUMN business_change, DROP COLUMN business_caller;
DROP TABLE business_connections;
ALTER TABLE app_builds DROP COLUMN business_contract;
ALTER TABLE releases DROP COLUMN business_contract, DROP COLUMN inventory_failed_at;
