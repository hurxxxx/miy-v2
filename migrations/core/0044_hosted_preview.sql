ALTER TABLE preview_browser_logins ADD COLUMN hosted_session_id uuid REFERENCES app_dev_sessions(id) ON DELETE CASCADE;
