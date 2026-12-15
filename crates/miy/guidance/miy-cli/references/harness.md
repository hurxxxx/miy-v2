# App integration checks

Before implementing a feature, read `docs/CONTRACT.md` or MCP `get_contract`.
After `component sync`, inspect the locked UI and call `list_components` and
`get_component` when you need the catalog or an example. Check the version
in `platform-components/miy.components.lock.json`. Read the defining file from the returned
`files` list with `get_component` and `file`, or inspect the synced source.
Check Button variants in `lib/primitives/button.tsx` for UI 2.1.2. Run
the full `miy app check` to catch unsupported props. Start with the existing
`DirectoryPicker` for people or organizations, `ShareEditor` for share grants,
and `FileTransferPanel` for small transfers. Import from `@miy/components/ui`.
Keep business role choices, revocation checks and storage references in the app
API. Record a concrete reason when a custom flow needs a custom component.

Use the platform-supplied `Identity` in the server and `runtime.api`,
`runtime.fileApi` and `runtime.navigate` in the browser. Report unsaved state via
`runtime.setNavigationState`. Use the UI `requestId()` utility for browser-generated
IDs. It works in internal IP-based HTTP frames as well as HTTPS.

## Navigation

Keep app initialization and the shared layout mounted during internal navigation.
Depend on the SDK method and the route parameters a query uses. Show pending
state in the affected view and cancel or ignore stale reads. In preview, test
list → detail → Back and confirm the initial API call runs once.

## App APIs

Read `docs/API.md`, `miy describe --topic api`, or MCP `get_cli_help`
with `topic=api` before changing an API. Existing apps can enable
`apiContract: "openapi-v1"` once generation and checks are wired.

## File integration

- Request only the necessary manifest permissions. Reading metadata, looking
  up a reservation or downloading needs `platform:files:read`. Reserving,
  uploading, completing, attaching, detaching and cancelling need
  `platform:files:write`. Review approval separately for each installation.
- Test an installation with **no external approvals** as well as one with
  only file reads approved. With no effective permission an installed app can
  receive `delegation_unavailable` without an HTTP status. Returning 500 for
  every missing status misreports this refusal. On a failed file operation
  use the permission needed for that operation and the verified caller:

  ```rust
  fn file_denied(identity: &miy_app_sdk::Identity, err: &miy_app_sdk::CallError, needed: &str) -> bool {
      err.status == Some(403)
          || (err.code == "delegation_unavailable"
              && !identity.context.effective_permissions.iter().any(|p| p == needed))
  }
  ```

  Map that case to a safe 403. Preserve other failure categories. A positive
  permission claim never replaces the resource ACL or the live SDK call.
- Use a non-nil hyphenated UUID for `FileCreate.request_id`, such as the string
  from `Uuid::new_v4()`. Store it with the original file name, size, bare media
  type (for example `text/plain`) and content reference in a committed row.
  After a conflict reload the winning row. Reuse its values on retry.
  A pending file can be uploaded. A ready file needs its app reference and
  attachment. For an attached file verify the reference before reporting success.
  Handle cancelled and expired files explicitly.
- Review `storage_*_permission_missing`, `storage_mime_invalid`,
  `storage_request_id_invalid` and `storage_attach_result_ignored` findings in
  `app check --harness-only`. These hints recognize direct Rust expressions
  under `src/`. They cannot resolve types, runtime values or macro expansions.
  Run the full `app check` for compilation. Test an approved save, a repeated
  save after a lost response and a read after the permission is revoked.

- Use the owning app's file route with `runtime.fileApi('/records/42/content')`.
  The SDK adds `/api/files`, so that example reaches `/api/files/records/42/content`.
  Check the resulting route against the app's server handler.
- Save the original request ID and reservation intent in the app DB before
  reserving in Core. When the reply is lost, look up the same request or file
  before attempting another write. Continue an incomplete upload on its existing
  reservation. If the bytes are already ready, finish the app reference and attach
  instead of uploading them again.
- Commit the app reference before attaching. For deletion, commit the removal of
  the reference and retain the cleanup intent until Core confirms detach. Report a
  pending cleanup or failure when the result is unknown. Retry with the same file
  ID and reference. Use the cancellation path for explicitly abandoned unattached
  objects.
- Recheck the current app ACL on both metadata and download routes. Verify that
  direct file requests are denied after access is revoked. Apply business filters
  before page limits or carry the next cursor until the list is complete.

## Verify before completing the change

Run `miy app check --harness-only` for an offline source and protected SDK review.
Follow `guidance.nextCommand` when present. Commit a reviewed baseline before
`miy app upgrade`. For the current SDK, `miy app setup` can repair missing
machine-local MCP files even when the guidance lock is current. The full
`miy app check` includes the same findings alongside build and integrity results.
Inspect reported locations and use acceptance tests to establish behavior.
Full check and CLI build stop for two direct patterns in `src/api.rs`.
Other findings are review prompts.

- `api_routes_method_overlap` means two handlers using the same HTTP method
  share one `routes!` call. Register each handler separately as shown in
  `docs/API.md`. Preserve existing paths and route tests.
- `api_read_handler_sql_write` means a GET or HEAD handler directly executes a
  mutating SQLx literal. Use a separate write method with a JSON request body,
  regenerate the OpenAPI files and test both users after a reload. Review
  indirect calls, dynamic SQL and code in other files separately.

The output also shows the guidance version installed in this project and the
version available from the current executable.

- For browser UI changes, record which shared components are used and test the
  supported HTTP and HTTPS modes relevant to the change.
- For file transfer changes, record tests for a lost reservation, upload or attach
  response, recovery using the same request ID, and a failed detach followed by
  successful cleanup. Test access denial and revocation with ordinary users.
- Record what actually ran in `docs/ACCEPTANCE.md`'s report format. Mark omitted
  scenarios `not_run` with a reason. Passing a build or a source review does not
  establish browser, database or permission behavior.
