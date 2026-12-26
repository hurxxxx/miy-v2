-- Built from verified OpenAPI input once, including immutable official releases.
-- Historical builds have no discoverable operations. Nothing to backfill.
ALTER TABLE app_builds ADD COLUMN shared_api jsonb;
ALTER TABLE releases ADD COLUMN shared_api jsonb;

-- The personal agent is not an installed application. Approval belongs to
-- the provider installation and never carries from dev to production.
ALTER TABLE installations
    ADD COLUMN agent_read boolean NOT NULL DEFAULT false,
    ADD COLUMN agent_write boolean NOT NULL DEFAULT false,
    ADD COLUMN agent_revision bigint NOT NULL DEFAULT 0,
    ADD CONSTRAINT agent_write_requires_read CHECK (NOT agent_write OR agent_read);
