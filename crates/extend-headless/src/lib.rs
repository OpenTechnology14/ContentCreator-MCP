// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
use feature_runtime::{catalog::Catalog, Result as FeatureResult, Runtime};
use rmcp::{
    handler::server::wrapper::Parameters, model::CallToolResult, schemars, tool, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[derive(Clone)]
pub struct ExtendServer {
    runtime: Runtime,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Workflow {
    workflow: String,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Profile {
    profile: String,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct JobRequest {
    profile: String,
    job_id: String,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    node_id: String,
    input: String,
    value: Value,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Creation {
    profile: String,
    workflow: String,
    edits: Vec<Edit>,
}
fn response<T: Serialize>(value: FeatureResult<T>) -> CallToolResult {
    match value {
        Ok(value) => {
            let value = json!({"schema_version":1,"result":value});
            CallToolResult::structured(value)
        }
        Err(error) => {
            let value = json!({"schema_version":1,"error":error});
            CallToolResult::structured_error(value)
        }
    }
}
fn public_job(mut job: feature_runtime::Job) -> Value {
    job.endpoint.clear();
    let mut value = json!(job);
    value.as_object_mut().unwrap().remove("endpoint");
    value
}
impl ExtendServer {
    pub fn new(runtime: Runtime) -> Self {
        Self { runtime }
    }
}
#[tool_router(server_handler)]
impl ExtendServer {
    #[tool(
        description = "Bounded supported and unavailable local feature catalog. No install/start actions."
    )]
    fn features(&self) -> CallToolResult {
        response(Ok(Catalog::bundled()))
    }
    #[tool(
        description = "Current saved local selection. Change selection in desktop setup or the local CLI only."
    )]
    fn selection(&self) -> CallToolResult {
        response(self.runtime.selection())
    }
    #[tool(
        description = "Read-only dependency observation for the saved selection; no installation or service startup."
    )]
    async fn plan(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> CallToolResult {
        response(match self.runtime.selection() {
            Ok(s) => self.runtime.observed_plan_cancellable(&s, context.ct).await,
            Err(e) => Err(e),
        })
    }
    #[tool(
        description = "Observe only selected local dependencies. Readiness expires after 30 seconds and is not creative acceptance."
    )]
    async fn readiness(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> CallToolResult {
        response(self.runtime.readiness_cancellable(context.ct).await)
    }
    #[tool(description = "Bounded existing profile IDs and kinds; no accounts or secrets.")]
    fn profiles(&self) -> CallToolResult {
        response(self.runtime.profiles())
    }
    #[tool(description = "Bundled validated workflow IDs; never executes raw workflow JSON.")]
    fn workflows(&self) -> CallToolResult {
        response(self.runtime.workflows())
    }
    #[tool(description = "Editable literal inputs for an exact bundled workflow ID.")]
    fn workflow_inputs(&self, Parameters(p): Parameters<Workflow>) -> CallToolResult {
        response(self.runtime.inputs(&p.workflow))
    }
    #[tool(
        description = "Read-only OBS status. Requires locally selected obs-read and enabled Stream pack."
    )]
    async fn obs_status(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> CallToolResult {
        response(self.runtime.obs_cancellable(false, context.ct).await)
    }
    #[tool(
        description = "Read-only existing OBS scenes, bounded to 100. Cannot switch scenes or start outputs."
    )]
    async fn obs_scenes(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> CallToolResult {
        response(self.runtime.obs_cancellable(true, context.ct).await)
    }
    #[tool(
        description = "Bounded recording identities for one Content profile. No file paths or media bytes."
    )]
    fn recordings(&self, Parameters(p): Parameters<Profile>) -> CallToolResult {
        response(self.runtime.recordings(&p.profile))
    }
    #[tool(
        description = "Create through one bundled ComfyUI workflow and validated literal edits; requires deliberate local comfy-create selection and existing approved models. Returns stable job ID. Never auto-retry an uncertain submission."
    )]
    async fn create(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
        Parameters(p): Parameters<Creation>,
    ) -> CallToolResult {
        response(
            self.runtime
                .create_cancellable(
                    &p.profile,
                    &p.workflow,
                    p.edits
                        .into_iter()
                        .map(|e| feature_runtime::workflow_inputs::InputEdit {
                            node_id: e.node_id,
                            input: e.input,
                            value: e.value,
                        })
                        .collect(),
                    context.ct,
                )
                .await
                .map(public_job),
        )
    }
    #[tool(
        description = "Profile-isolated saved job identities and typed output references, including recovery after restart."
    )]
    fn jobs(&self, Parameters(p): Parameters<Profile>) -> CallToolResult {
        response(
            self.runtime
                .list_jobs(&p.profile)
                .map(|jobs| jobs.into_iter().map(public_job).collect::<Vec<_>>()),
        )
    }
    #[tool(
        description = "Observe a known job through bounded ComfyUI history; does not replay a request."
    )]
    async fn job_status(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
        Parameters(p): Parameters<JobRequest>,
    ) -> CallToolResult {
        response(
            self.runtime
                .job_cancellable(&p.profile, &p.job_id, false, context.ct)
                .await
                .map(public_job),
        )
    }
    #[tool(
        description = "Abandon local job observation. This does NOT cancel GPU work or interrupt other clients; status can still recover it."
    )]
    async fn abandon_job(
        &self,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
        Parameters(p): Parameters<JobRequest>,
    ) -> CallToolResult {
        response(
            self.runtime
                .job_cancellable(&p.profile, &p.job_id, true, context.ct)
                .await
                .map(public_job),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn job_results_never_disclose_private_recovery_endpoint_or_service_errors() {
        let job = feature_runtime::Job {
            id: "id".into(),
            profile: "content-main".into(),
            workflow: "bundled".into(),
            state: "queued".into(),
            prompt_id: Some("prompt".into()),
            outputs: vec![],
            failure_code: None,
            endpoint: "http://private-marker.invalid".into(),
        };
        let result = public_job(job);
        assert!(!result.to_string().contains("private-marker"));
        assert!(result.get("endpoint").is_none());
        assert_eq!(
            response::<Value>(Err(feature_runtime::Error::new(
                "dependency_unavailable",
                "Selected local service is unavailable"
            )))
            .is_error,
            Some(true)
        );
    }
}
