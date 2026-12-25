-- A dev submission records a candidate for human review. It never creates
-- a production job or authorizes a promotion by itself.
CREATE TABLE promotion_requests (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    app_id text NOT NULL REFERENCES apps(id),
    release_id uuid NOT NULL REFERENCES releases(id),
    actor text NOT NULL REFERENCES users(id),
    delegation_id uuid,
    request_id uuid NOT NULL,
    summary text NOT NULL CHECK(length(trim(summary)) BETWEEN 1 AND 2000),
    evidence_hash text NOT NULL CHECK(length(evidence_hash)=64),
    submitted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    resolved_at timestamptz,
    resolved_by text REFERENCES users(id),
    decision text CHECK(decision IN ('approved','rejected','withdrawn')),
    reason text,
    job_id uuid UNIQUE REFERENCES runtime_jobs(id),
    UNIQUE(actor,request_id),
    CHECK((decision IS NULL)=(resolved_at IS NULL) AND (decision IS NULL)=(resolved_by IS NULL)),
    CHECK((job_id IS NOT NULL)=(decision IS NOT DISTINCT FROM 'approved')),
    CHECK((reason IS NOT NULL)=(decision IS NOT DISTINCT FROM 'rejected'))
);
CREATE UNIQUE INDEX promotion_open ON promotion_requests(app_id) WHERE decision IS NULL;
CREATE INDEX promotion_history ON promotion_requests(app_id,submitted_at DESC);
