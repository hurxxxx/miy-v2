-- Preserve the time of the console identity check across device approval and
-- token rotation. A previous login with no trustworthy auth_time stays unknown.
ALTER TABLE cli_device_authorizations ADD COLUMN verified_at timestamptz;
ALTER TABLE cli_sessions ADD COLUMN verified_at timestamptz;
