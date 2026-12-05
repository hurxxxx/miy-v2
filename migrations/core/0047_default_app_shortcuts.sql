-- A person's saved shortcut list per portal environment. Without a row the portal
-- shows the default shortcuts (default official apps, and in dev the person's own
-- apps) instead of an empty list.
CREATE TABLE app_shortcut_lists (
    user_id text NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    environment text NOT NULL CHECK (environment IN ('dev','prod')),
    saved_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (user_id, environment)
);
-- Lists carried over by 0046 or saved since then stay as saved. A list emptied
-- after 0046 has no rows to tell it apart and returns to the defaults.
INSERT INTO app_shortcut_lists(user_id, environment)
SELECT DISTINCT user_id, environment FROM app_shortcuts;
