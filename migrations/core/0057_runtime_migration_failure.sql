-- A failed migration may identify the file and SQLSTATE. PostgreSQL messages,
-- statements and failing row values are never copied into the job receipt.
ALTER TABLE runtime_jobs ADD COLUMN migration_failure jsonb;
