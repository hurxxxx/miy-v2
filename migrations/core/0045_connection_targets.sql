-- Each approved manifest permission pins one concrete target for the lifetime of
-- that consent. Target deletion leaves historical consent auditable and unusable.
ALTER TABLE installation_permissions ADD COLUMN connection_targets jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(connection_targets)='object');
ALTER TABLE installation_permission_history ADD COLUMN connection_targets jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(connection_targets)='object');
CREATE FUNCTION legacy_connection_targets(approved jsonb) RETURNS jsonb LANGUAGE sql STABLE AS $$
    SELECT coalesce(jsonb_object_agg(p,a.app_instance_id),'{}')
    FROM jsonb_array_elements_text(approved) p
    JOIN apps a ON a.id=split_part(p,':',2) AND a.app_key=a.id
    WHERE p LIKE 'app:%'
$$;
UPDATE installation_permissions SET connection_targets=legacy_connection_targets(permissions);
UPDATE installation_permission_history SET connection_targets=legacy_connection_targets(permissions);
DROP FUNCTION legacy_connection_targets(jsonb);

CREATE OR REPLACE FUNCTION carry_installation_consent() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    prior installation_permissions%ROWTYPE;
    target installation_permissions%ROWTYPE;
    requested jsonb;
    reviewed jsonb;
    granted jsonb;
    targets jsonb;
    decider text;
    next_revision bigint;
BEGIN
    SELECT * INTO prior FROM installation_permissions
        WHERE installation_id = NEW.id AND release_id = OLD.release_id;
    SELECT * INTO target FROM installation_permissions
        WHERE installation_id = NEW.id AND release_id = NEW.release_id;
    IF prior.installation_id IS NULL AND target.installation_id IS NULL THEN
        RETURN NEW;
    END IF;

    SELECT manifest->'requestedPermissions' INTO STRICT requested FROM releases
        WHERE id = NEW.release_id AND app_id = NEW.app_id;
    SELECT coalesce(prior.reviewed_permissions, manifest->'requestedPermissions') INTO STRICT reviewed
        FROM releases WHERE id = OLD.release_id AND app_id = NEW.app_id;
    -- On rollback, even an empty current decision supersedes an old target grant.
    IF prior.installation_id IS NULL THEN
        reviewed := '[]'::jsonb;
    END IF;
    reviewed := retained_installation_permissions(reviewed, requested);
    granted := retained_installation_permissions(prior.permissions, requested);
    SELECT coalesce(jsonb_object_agg(key,value),'{}') INTO targets
        FROM jsonb_each(prior.connection_targets) WHERE granted ? key;
    decider := coalesce(prior.approved_by, target.approved_by);
    INSERT INTO installation_permissions
        (installation_id, release_id, revision, permissions, reviewed_permissions, approved_by, approved_at, connection_targets)
    VALUES (NEW.id, NEW.release_id, 1, granted, reviewed, decider, coalesce(prior.approved_at, target.approved_at), targets)
    ON CONFLICT (installation_id, release_id) DO UPDATE SET
        revision = installation_permissions.revision + 1, permissions = excluded.permissions,
        reviewed_permissions = excluded.reviewed_permissions, approved_by = excluded.approved_by,
        approved_at = excluded.approved_at, connection_targets = excluded.connection_targets
    RETURNING revision INTO next_revision;
    INSERT INTO installation_permission_history
        (installation_id, release_id, revision, permissions, actor, inherited_from_release_id, connection_targets)
    VALUES (NEW.id, NEW.release_id, next_revision, granted, decider, OLD.release_id, targets);
    RETURN NEW;
END $$;
