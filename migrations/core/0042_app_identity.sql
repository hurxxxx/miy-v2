-- The public UUID addresses one registration for its entire lifetime. Existing
-- operational foreign keys keep their original value. New personal apps use
-- an opaque, immutable storage key derived from their UUID.
ALTER TABLE apps ADD COLUMN app_instance_id uuid NOT NULL DEFAULT gen_random_uuid() UNIQUE;
ALTER TABLE apps ADD COLUMN app_key text;
ALTER TABLE apps ADD COLUMN owner_subject text REFERENCES users(id);
UPDATE apps SET app_key=id;
UPDATE apps a SET owner_subject=r.actor FROM app_registrations r
 WHERE r.app_id=a.id AND r.status='approved'
 AND NOT EXISTS (SELECT 1 FROM official_apps o WHERE o.app_id=a.id);
ALTER TABLE apps ALTER COLUMN app_key SET NOT NULL;
CREATE UNIQUE INDEX apps_owner_key ON apps(owner_subject,app_key) NULLS NOT DISTINCT;
CREATE TABLE legacy_app_aliases (
    app_key text PRIMARY KEY, app_instance_id uuid NOT NULL UNIQUE
);
INSERT INTO legacy_app_aliases SELECT id,app_instance_id FROM apps;

CREATE FUNCTION init_app_identity() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.app_key := coalesce(NEW.app_key, NEW.id);
    IF EXISTS(SELECT 1 FROM legacy_app_aliases WHERE app_key=NEW.id AND app_instance_id<>NEW.app_instance_id) THEN
        RAISE EXCEPTION 'retired_app_alias';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER app_identity_insert BEFORE INSERT ON apps FOR EACH ROW EXECUTE FUNCTION init_app_identity();
CREATE FUNCTION keep_app_identity() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.id,NEW.app_instance_id,NEW.owner_subject,NEW.app_key) IS DISTINCT FROM
       (OLD.id,OLD.app_instance_id,OLD.owner_subject,OLD.app_key) THEN
        RAISE EXCEPTION 'immutable_app_identity';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER app_identity_update BEFORE UPDATE ON apps FOR EACH ROW EXECUTE FUNCTION keep_app_identity();

ALTER TABLE app_registrations ADD COLUMN app_key text;
ALTER TABLE app_registrations ADD COLUMN app_instance_id uuid;
UPDATE app_registrations r SET app_key=r.app_id,app_instance_id=coalesce(
 (SELECT a.app_instance_id FROM apps a WHERE a.id=r.app_id),gen_random_uuid());
ALTER TABLE app_registrations ALTER COLUMN app_key SET NOT NULL;
ALTER TABLE app_registrations ALTER COLUMN app_instance_id SET NOT NULL;
ALTER TABLE app_registrations ALTER COLUMN app_instance_id SET DEFAULT gen_random_uuid();
CREATE UNIQUE INDEX registration_owner_key ON app_registrations(actor,app_key);
CREATE FUNCTION init_registration_key() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.app_key := coalesce(NEW.app_key,NEW.app_id);
    RETURN NEW;
END $$;
CREATE TRIGGER registration_key_insert BEFORE INSERT ON app_registrations FOR EACH ROW EXECUTE FUNCTION init_registration_key();
