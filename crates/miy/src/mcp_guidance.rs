//! The two transports publish the same immutable, bundled documentation.
//! No URI or prompt argument is ever resolved against the caller's filesystem.
use crate::{bundle, cli_guidance, contract};
use rmcp::{ErrorData as McpError, model::*};

struct Guide {
    uri: &'static str,
    title: &'static str,
    mime: &'static str,
    read: fn() -> String,
}

const GUIDES: &[Guide] = &[
    Guide {
        uri: "miy://contracts/v1alpha1",
        title: "Full MIY application development contract",
        mime: "application/json",
        read: || contract::get_contract().to_string(),
    },
    Guide {
        uri: "miy://guides/sdk",
        title: "SDK and runtime contract",
        mime: "text/markdown",
        read: || bundle::GUIDANCE.to_owned(),
    },
    Guide {
        uri: "miy://guides/api",
        title: "App API design",
        mime: "text/markdown",
        read: || cli_guidance::API_GUIDE.to_owned(),
    },
    Guide {
        uri: "miy://guides/workflow",
        title: "Project setup, development and delivery",
        mime: "text/markdown",
        read: || cli_guidance::WORKFLOW.to_owned(),
    },
    Guide {
        uri: "miy://guides/business",
        title: "Model and reuse business resources safely",
        mime: "text/markdown",
        read: || cli_guidance::BUSINESS.to_owned(),
    },
];

pub(crate) fn resources() -> ListResourcesResult {
    ListResourcesResult {
        resources: GUIDES
            .iter()
            .map(|g| Resource::new(g.uri, g.title).with_mime_type(g.mime))
            .collect(),
        ..Default::default()
    }
}

pub(crate) fn read(uri: &str) -> Result<ReadResourceResponse, McpError> {
    let guide = GUIDES
        .iter()
        .find(|g| g.uri == uri)
        .ok_or_else(|| McpError::resource_not_found("unknown_resource", None))?;
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text((guide.read)(), guide.uri).with_mime_type(guide.mime),
    ])
    .into())
}

struct Task {
    name: &'static str,
    title: &'static str,
    text: &'static str,
}

const TASKS: &[Task] = &[
    Task {
        name: "develop_app",
        title: "Develop and test an app in the selected dev workspace",
        text: "Check get_contract and the project's pinned CLI and SDK. Confirm who should be able to test a new app before registration. For a registered app, check get_development_context and its immutable appInstanceId, effective actions and permission review. Use list_components and get_component before writing shared UI. Check the locked version and read the file defining the props. Preserve protected files and existing SQL. Implement the requested feature, run the full project app check, then verify it with a signed-in dev preview. Report missing approvals and untested steps. Never print credentials or change prod.",
    },
    Task {
        name: "review_dev_release",
        title: "Review a dev release before deployment",
        text: "Use get_development_context for the selected dev app. Match appInstanceId, build actor, source pin and successful build receipt. Wait for job resume to finish before running app deploy --environment dev --dry-run. Report blockers, approval requirements, database effects and the exact release to the user. This review is read-only. Do not submit the deployment, accept a release, grant permissions or promote to prod.",
    },
    Task {
        name: "verify_isolation",
        title: "Check app, data and approval boundaries",
        text: "Review the selected app with get_development_context and the SDK contract. Compare requested permissions with effective dev approvals. Check the app uses SDK identity, object authorization, its assigned database and platform file handles. Use authorized test identities and synthetic records only. Report which boundaries were verified and which remain untested. Never expose tokens, connect to core or another app's database, or modify prod.",
    },
    Task {
        name: "connect_business_data",
        title: "Find a provider and verify a typed app connection",
        text: "Check get_development_context and miy://guides/business. Use search_business_catalog with user terminology. Inspect synthetic examples. Reuse a matching provider through a pinned app import with minimum operations. When this app owns new data, declare the resource in src/business.json and regenerate. Review the resulting diff and test dev isolation, conflicting revisions and denied access. Keep actual data out of developer tools. Report missing grants. Stop before changing them or deploying.",
    },
];

pub(crate) fn prompts() -> ListPromptsResult {
    ListPromptsResult {
        prompts: TASKS
            .iter()
            .map(|t| Prompt::new(t.name, Some(t.title), None))
            .collect(),
        ..Default::default()
    }
}

pub(crate) fn prompt(request: GetPromptRequestParams) -> Result<GetPromptResponse, McpError> {
    if request.arguments.is_some_and(|args| !args.is_empty()) {
        return Err(McpError::invalid_params(
            "unexpected_prompt_arguments",
            None,
        ));
    }
    let task = TASKS
        .iter()
        .find(|t| t.name == request.name)
        .ok_or_else(|| McpError::invalid_params("unknown_prompt", None))?;
    Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, task.text)]).into())
}

// Keep the ServerHandler surface identical for project stdio and authenticated HTTP.
macro_rules! handlers {
    () => {
        async fn list_resources(
            &self,
            _: Option<rmcp::model::PaginatedRequestParams>,
            _: rmcp::service::RequestContext<rmcp::RoleServer>,
        ) -> Result<rmcp::model::ListResourcesResult, rmcp::ErrorData> {
            Ok($crate::mcp_guidance::resources())
        }

        async fn read_resource(
            &self,
            request: rmcp::model::ReadResourceRequestParams,
            _: rmcp::service::RequestContext<rmcp::RoleServer>,
        ) -> Result<rmcp::model::ReadResourceResponse, rmcp::ErrorData> {
            $crate::mcp_guidance::read(&request.uri)
        }

        async fn list_prompts(
            &self,
            _: Option<rmcp::model::PaginatedRequestParams>,
            _: rmcp::service::RequestContext<rmcp::RoleServer>,
        ) -> Result<rmcp::model::ListPromptsResult, rmcp::ErrorData> {
            Ok($crate::mcp_guidance::prompts())
        }

        async fn get_prompt(
            &self,
            request: rmcp::model::GetPromptRequestParams,
            _: rmcp::service::RequestContext<rmcp::RoleServer>,
        ) -> Result<rmcp::model::GetPromptResponse, rmcp::ErrorData> {
            $crate::mcp_guidance::prompt(request)
        }
    };
}
pub(crate) use handlers;

pub(crate) fn capabilities() -> ServerCapabilities {
    ServerCapabilities::builder()
        .enable_tools()
        .enable_resources()
        .enable_prompts()
        .build()
}
