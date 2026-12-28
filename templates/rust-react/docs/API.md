# App API contract

- Register app API handlers only through `OpenApiRouter::routes(routes!(...))`. Use `#[utoipa::path]`, typed Rust inputs and outputs, app-relative paths, unique stable `operationId`s and local references. The same registration builds the live route and OpenAPI 3.1 operation.
- Match the wire contract. Cover parameters, omitted versus null fields, success and error responses, and media types. Record file headers and limits. For WebSockets, record the upgrade and message protocol. Version breaking operations.
- Use generated TypeScript types with `runtime.api`, `runtime.fileApi` or `runtime.live`. Use platform-verified `Identity`, the app's ACL and its injected DB. Keep reads free of business writes. Approved cross-app calls use the Rust backend only.

Use the same router to serve requests and generate documentation. Pass `router().with_state(pool).into()` to the SDK and call `router().get_openapi()` to generate or check the OpenAPI document. A separate `ApiDoc::openapi()` list can pass a file comparison even after a runtime method or path changes. `api_router_contract_review` flags this pattern for review.

New apps can follow `GET /ping` in `src/api.rs` and `web/src/api.ts`. Existing apps can follow a registered operation and its generated types.

The starter enables the `uuid` and `chrono` features of `utoipa`. For an older project using `Uuid` or `DateTime<Utc>` in a schema, add those features to its existing `utoipa` dependency and update the app's Cargo.lock. Verify the generated OpenAPI formats with `miy app check`.

The browser SDK exposes a stable error code through `ApiError.code`. Map known codes to localized, actionable text in the app. For example, `duplicate_code` can prompt the user to choose a different asset code. Give unknown failures a neutral message and a request ID when available. The SDK does not forward arbitrary server error messages, which may contain private data.

## Adding endpoints

Give each handler its own registration. Two GET handlers inside a single
`routes!(...)` can trigger an overlapping method panic even on different paths.
Keep existing endpoints and their tests when adding the new ones.

```rust
let mut router = OpenApiRouter::new()
    .routes(routes!(ping))       // GET /ping
    .routes(routes!(get_note))   // GET /note
    .routes(routes!(save_note)); // PUT /note
```

GET and HEAD are reads. The client can retry them. Keep changes in a separate
POST, PUT, PATCH or DELETE handler. Use JSON for private values. Query strings
can be recorded by the network and server. For a personal record, derive the
key from the SDK's verified `Identity.user_id` on both reads and writes.

```ts
await runtime.api("/note", {
  method: "PUT",
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ text }),
});
```

Run `miy app check --harness-only` while editing. The CLI can flag overlapping
methods in a single macro and direct SQL writes from a read handler in
`src/api.rs`. Check indirect calls, computed SQL and other modules separately.
Exercise a saved value after reload with two signed-in users. Verify each
user sees only their own record and repeated reads keep the value unchanged.

## Regenerating the contract

1. Install dependencies with `pnpm install --frozen-lockfile`.
2. Run `pnpm api:generate` and commit `docs/openapi.json` and `web/src/api.generated.ts` with the handler and tests.
3. Run `miy app check`. The quick `--harness-only` check validates file structure. Full checks and server builds compare the generated files when `apiContract` is `openapi-v1`.

## Local preview authentication

Run `miy app dev` and open the loopback URL. The CLI authorizes the dev runner and database. The app receives the identity of the person signed in through the dev portal in that browser. The same SDK handlers run locally and in deployed frames. Keep business rules on the backend and use the verified Identity on each request. The gateway routes backend platform calls using a short-lived proof for that browser user.

For a two-person approval flow, open the same URL in two separate browser profiles. Give both accounts dev app access and sign in as the requester in one and the approver in the other. Before the first dev deployment, each tester needs develop access. User search and files also need the current dev release's approved permissions. Signing out in the dev portal ends that profile's preview authorization.

For connections between apps, see [Sharing an API](CONTRACT.md#sharing-an-api).
