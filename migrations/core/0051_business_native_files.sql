-- A stable FK for receipts of the application's own standard attachments.
-- It is derived from an existing installation decision. A native entry
-- never makes a resource visible to any other app or OAuth client.
ALTER TABLE business_connections
    DROP CONSTRAINT business_connections_channel_check,
    ADD CONSTRAINT business_connections_channel_check
        CHECK (channel IN ('workspace','app','agent','local','service','native')),
    ADD CONSTRAINT business_native_file_scope CHECK (channel <> 'native' OR
        (operations <@ ARRAY['attach','download']::text[] AND NOT subscribe
         AND record_ids = '{}' AND fields = ARRAY['id']::text[]));
