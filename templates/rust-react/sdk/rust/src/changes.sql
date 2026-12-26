-- Optional. Copy into the provider's next migration only for confirmed MCP changes.
-- Each installation has its own database. No business data is copied here.
CREATE TABLE app.miy_change_receipts (
    actor text NOT NULL,
    request_id uuid NOT NULL,
    input_hash text NOT NULL,
    applied_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (actor, request_id)
);
