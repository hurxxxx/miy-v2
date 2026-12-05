CREATE TABLE app_shortcuts (
    user_id text NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    environment text NOT NULL CHECK (environment IN ('dev','prod')),
    app_instance_id uuid NOT NULL REFERENCES apps(app_instance_id) ON DELETE CASCADE,
    position integer NOT NULL,
    PRIMARY KEY (user_id, environment, app_instance_id)
);
INSERT INTO app_shortcuts(user_id,environment,app_instance_id,position)
SELECT p.user_id,i.environment,a.app_instance_id,pin.position
FROM user_preferences p CROSS JOIN LATERAL unnest(p.pinned_apps) WITH ORDINALITY pin(id,position)
JOIN apps a ON a.id=pin.id JOIN installations i ON i.app_id=a.id
JOIN users u ON u.id=p.user_id AND u.enabled
WHERE i.runtime_status <> 'removed' AND (
    (NOT EXISTS (SELECT FROM app_controls c WHERE c.app_id=a.id AND c.disabled)
     AND EXISTS (SELECT FROM effective_grants g WHERE g.user_id=u.id AND g.app_id=a.id
                 AND g.environment=i.environment AND g.permission='use'))
    OR (i.environment='dev' AND (u.admin OR EXISTS (SELECT FROM effective_grants g
        WHERE g.user_id=u.id AND g.app_id=a.id AND g.environment='dev' AND g.permission='develop'))));
ALTER TABLE user_preferences DROP COLUMN pinned_apps;

CREATE TABLE recent_app_opens (
    user_id text NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    installation_id uuid NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    opened_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (user_id, installation_id)
);
ALTER TABLE apps ADD COLUMN dev_icon_key text;
ALTER TABLE release_checks ADD COLUMN accepted_icon_key text;
ALTER TABLE installations ADD COLUMN promoted_icon_key text;
