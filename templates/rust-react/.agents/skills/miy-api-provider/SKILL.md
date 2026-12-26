---
name: miy-api-provider
description: Expose a selected JSON operation from this MIY app to another app. Use when designing a provider contract or changing an existing shared endpoint.
---

Read “Sharing an API” in docs/CONTRACT.md. Agree on the minimal fields and actions before adding an endpoint. Keep existing internal APIs private. Use names based on the resource, for example GET /shared/v1/parts/{id}.

Reuse the app's access checks and domain service. Authorize the verified user before selecting or updating a row, including access through groups. Core only checks app admission. Use GET /common/v1/… solely for identical, company-wide information. Return only the agreed projection. A caller cannot make a further app hop from this handler.

Follow the app router pattern in src/api.rs. Define typed parameters, response and error schemas. Run pnpm api:generate and .miy-tools/miy app check. Test both visible and restricted records and an unavailable dependency. For a change, handle version conflicts and duplicate request IDs in the same transaction as the business update.

Start the handoff with appKey from manifest.json, the immutable provider instance UUID and releaseId when deployed. Include the exact permission string for each operation, version, method, relative path, operation ID, inputs, synthetic request/response, error codes and required access. Retain existing paths on breaking changes. Use a new version alongside them.

Only when asked for personal changes via remote MCP, follow “Optional personal changes through remote MCP” in docs/CONTRACT.md. Use a reviewed JSON operation, the separate SDK changes route and a provider-owned transactional receipt. Require a version check, verify the user's access on each attempt and test rollback and duplicate confirmation. Do not mark an operation with external effects or silently mark all write APIs. Personal approval is separate from app-to-app approval.
