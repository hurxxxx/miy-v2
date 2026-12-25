-- A consumer that cannot receive must hold back its own events only. Core
-- takes each event over from the producer's outbox once and keeps one row per
-- subscription until that consumer has it: identifiers and change metadata,
-- never record values. The replaced table held receipts of events that are
-- still in the outbox, and an inbox ignores an event it already has.
DROP TABLE business_delivery;
CREATE TABLE business_delivery (
    connection_id uuid NOT NULL REFERENCES business_connections(id) ON DELETE CASCADE,
    event_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    event jsonb NOT NULL,
    -- Only the oldest row of a connection is tried, so only that row waits.
    attempts integer NOT NULL DEFAULT 0,
    retry_at timestamptz,
    PRIMARY KEY(connection_id,event_id)
);
CREATE INDEX business_delivery_order ON business_delivery(connection_id,occurred_at,event_id);

-- An upload stays pending until its app has confirmed the attachment. Uploads
-- left behind by a refused or unanswered commit are settled with the app.
UPDATE app_files SET status='pending',expires_at=clock_timestamp()+interval '24 hours'
    WHERE status='ready' AND business_change IS NOT NULL;
CREATE INDEX app_files_unsettled ON app_files(installation_id,updated_at)
    WHERE status='pending' AND business_change IS NOT NULL;

-- A prepared change belongs to the personal link it was reviewed under. The
-- link is no longer part of the request itself, so the same request can be
-- prepared again after the person linked the client once more.
DELETE FROM business_changes;
ALTER TABLE business_changes ADD COLUMN link_id uuid;

-- Every call leaves a record of its use, which is removed after 90 days.
CREATE INDEX business_access_age ON business_access(created_at);
