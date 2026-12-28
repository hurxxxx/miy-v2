-- The console pages domain events by descending id. Keep request traffic
-- in the original log, without reading every request to fill a change page.
CREATE INDEX audit_changes_id ON audit (id DESC)
    WHERE action !~ '^[A-Z]+:[0-9]{3}$';
