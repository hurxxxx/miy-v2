CREATE TABLE pms_space_visits (
    user_id text NOT NULL,
    space_id text NOT NULL REFERENCES pms_spaces(id) ON DELETE CASCADE,
    visited_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (user_id, space_id)
);
CREATE TABLE pms_task_visits (
    user_id text NOT NULL,
    task_id text NOT NULL REFERENCES pms_tasks(id) ON DELETE CASCADE,
    visited_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (user_id, task_id)
);
