# Acceptance evidence

After testing, copy the exact dev releaseId from `app status` into a JSON report.
Record observed results, not planned tests. Keep credentials and sensitive data out
of evidence. Commit reproducible test code where appropriate; artifact references
are user attestations, not uploaded/verified by the server.

```json
{
  "releaseId": "EXACT-DEV-RELEASE-UUID",
  "checks": [
    {"scope":"browser navigation", "actor":"developer", "result":"passed", "evidence":"App and shell links, back/forward: cancel preserves draft; accept navigates; saved state does not prompt"},
    {"scope":"cross-user authorization", "actor":"two ordinary users", "result":"not_run", "evidence":"Not tested yet; no claim of user data isolation"}
  ]
}
```

Run `app accept --note 'actual summary' --report acceptance.json` only after the
listed checks. The report must have at least one passed result. Unresolved failed
checks cannot be approved. `app status` exposes the recorder, time, exact release,
checks and legacy/unstructured status to app managers.

Consider these integration boundaries for the app's actual changes:

- Local preview: browser identity, the selected dev DB and approved platform or business operations.
- Preview lifecycle: dev → dev-stop → dev; port/lock released and local data retained.
- Identity: ordinary users, another owner, anonymous and denied users; verify server results.
- Navigation: app links, platform menu, back/forward, refresh; cancel and allow with dirty and saved state.
- Update: existing records and migration history survive a new dev release; verify version/image.
- Delivery: status and deployed browser route, not job submission alone. Production is a separate authorized action.
- Connections: test user and field scope, isolation, stale revision, replay and revocation. Use synthetic records. Report any incomplete checks explicitly.

## Request review

For a requested production review, use the accepted release above. Create `review.json` with a new UUID in `requestId`, the exact `releaseId` and a short `summary` of the change and its observed limits. Run `miy app request-promotion --input @review.json` once. On uncertainty check `miy app promotion-status` and retry only with the same request. Withdraw an obsolete request with `miy app withdraw-promotion --id ID`. Keep the job ID for follow-up. Only the authorized reviewer decides whether to promote. A development delegation cannot make that decision.

Use not_run and a reason when a boundary was not exercised; do not invent a pass.
The checklist is development guidance. `app check` cannot replace browser/DB tests.

For a complete structured input document, include the note:

```json
{
  "releaseId": "EXACT-DEV-RELEASE-UUID",
  "note": "Observed acceptance checks",
  "checks": [
    {"scope":"browser workflow","actor":"ordinary user","result":"passed","evidence":"Recorded test run and actual outcome"}
  ]
}
```

Use `app accept --input @acceptance-input.json` or explicit stdin with `--input -`. Do not combine it with note/release/report flags. Unknown fields are rejected. Inspect the generated input schema with `describe --command "app accept"`. Promotion is a separate user-authorized operation: `miy --context CONTEXT --app APP --yes app promote --environment prod --release RELEASE_ID`. The same command returns production to a release that it ran before, even when dev already has the next one, as long as no migration reached the production database since. Only the app code goes back. Production records and files stay as they are.
