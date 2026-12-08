// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! Local feature services shared by the desktop, CLI and stdio MCP. No webview dependency.
pub mod catalog;
pub mod comfyui;
pub mod inventory;
pub mod obs;
pub mod observation;
pub mod preferences;
mod probe_process;
pub mod profiles;
use comfyui::TransportPolicy::DirectLocal;
pub use tokio_util::sync::CancellationToken;
pub mod workflow_inputs;
use catalog::{Catalog, Plan, Selection};
use fs2::FileExt;
use local_settings::{LocalSettings, OsCredentials};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize)]
pub struct Error {
    pub code: String,
    pub message: String,
}
pub type Result<T> = std::result::Result<T, Error>;
impl Error {
    pub fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn invalid() -> Self {
        Self::new(
            "invalid_input",
            "Unknown, unsupported or invalid selection/input",
        )
    }
    fn storage() -> Self {
        Self::new("storage_unavailable", "Local state needs recovery")
    }
    fn dependency() -> Self {
        Self::new(
            "dependency_unavailable",
            "Selected local service is unavailable or incompatible",
        )
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Error {}

/// Application-owned OS-local root, identical to Extend's existing root.
pub fn default_root() -> Result<PathBuf> {
    dirs::data_local_dir()
        .map(|p| p.join("ContentCreatorMCP"))
        .ok_or_else(Error::storage)
}
#[derive(Clone)]
pub struct Runtime {
    root: PathBuf,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub id: String,
    pub profile: String,
    pub workflow: String,
    pub state: String,
    pub prompt_id: Option<String>,
    pub outputs: Vec<comfyui::PromptOutputRef>,
    // The validated local endpoint is private recovery metadata, not a tool result.
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_code: Option<String>,
}
#[derive(Default, Deserialize, Serialize)]
struct Jobs {
    entries: Vec<Job>,
}
impl Runtime {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    fn store(&self) -> Result<LocalSettings> {
        LocalSettings::new(self.root.join("feature-setup"), "selection")
            .map_err(|_| Error::storage())
    }
    fn jobs(&self) -> Result<LocalSettings> {
        LocalSettings::new(self.root.join("feature-setup"), "jobs").map_err(|_| Error::storage())
    }
    pub fn selection(&self) -> Result<Selection> {
        let selection = self.store()?.load().map_err(|_| Error::storage())?;
        Catalog::bundled().plan(&selection, std::env::consts::OS, &BTreeSet::new())?;
        Ok(selection)
    }
    pub fn save(&self, mut selection: Selection, expected_revision: u64) -> Result<Selection> {
        Catalog::bundled().plan(&selection, std::env::consts::OS, &BTreeSet::new())?;
        // Same shared environment owner lock as setup-wizard and the existing Python CLI.
        let _install = lock(&self.root.join("module-setup"), ".module-install.lock")?;
        let _lock = lock(&self.root.join("feature-setup"), ".selection.lock")?;
        let _observations = self.observation_write_owner()?;
        let prior = self.selection()?;
        if prior.revision != expected_revision {
            return Err(Error::new(
                "revision_conflict",
                "Selection changed; reload before saving",
            ));
        }
        selection.revision = prior.revision.checked_add(1).ok_or_else(Error::invalid)?;
        self.store()?
            .save(&selection)
            .map_err(|_| Error::storage())?;
        Ok(selection)
    }
    pub fn plan(&self, selection: &Selection, available: &BTreeSet<String>) -> Result<Plan> {
        let mut available = available.clone();
        available.insert("local-network".into());
        Catalog::bundled().plan(selection, std::env::consts::OS, &available)
    }
    pub fn require_selection(&self, feature: &str) -> Result<()> {
        let selection = self.selection()?;
        if !selection.features.contains(feature) {
            return Err(Error::new(
                "feature_disabled",
                "Select this feature locally in setup first",
            ));
        }
        let plan = self.plan(&selection, &BTreeSet::new())?;
        if plan.blocked_features.contains_key(feature) {
            return Err(Error::new(
                "dependency_skipped",
                "A required dependency was skipped in setup",
            ));
        }
        Ok(())
    }
    pub fn require(&self, feature: &str) -> Result<()> {
        self.require_selection(feature)?;
        // Preserve independently disabled legacy packs; local feature selection cannot bypass them.
        if let Some(pack) = match feature {
            "obs-read" => Some("stream"),
            "comfy-create" | "recording-discovery" | "workflow-discovery" => Some("content"),
            id if id.starts_with("module:") => match Catalog::bundled()
                .features
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.group.as_str())
            {
                Some("creator") => Some("content"),
                Some("stream") => Some("stream"),
                _ => None,
            },
            _ => None,
        } {
            self.preferences()?
                .require_pack(pack)
                .map_err(|_| Error::new("pack_disabled", "Enable the workspace locally first"))?;
        }
        Ok(())
    }
    pub fn selected_modules(&self) -> Result<Vec<String>> {
        let selection = self.selection()?;
        let plan = self.plan(&selection, &BTreeSet::new())?;
        Ok(plan
            .dependencies
            .iter()
            .filter(|d| d.action != "skip")
            .filter_map(|d| d.id.strip_prefix("module:").map(str::to_owned))
            .collect())
    }
    pub fn require_dependency(&self, dependency: &str) -> Result<()> {
        let selection = self.selection()?;
        let plan = self.plan(&selection, &BTreeSet::new())?;
        let item = plan
            .dependencies
            .iter()
            .find(|d| d.id == dependency && d.action != "skip")
            .ok_or_else(|| {
                Error::new(
                    "dependency_not_selected",
                    "Dependency is outside the saved feature plan",
                )
            })?;
        if item.required_by.iter().any(|id| self.require(id).is_ok()) {
            Ok(())
        } else {
            Err(Error::new(
                "feature_disabled",
                "Selected feature is blocked",
            ))
        }
    }
    fn preferences(&self) -> Result<preferences::Preferences> {
        let store = LocalSettings::new(self.root.join("mcp-settings"), "preferences")
            .map_err(|_| Error::storage())?;
        let prefs: preferences::Preferences = if store.path().exists() {
            store.load().map_err(|_| Error::storage())?
        } else {
            preferences::Preferences::initial()
        };
        prefs.validate().map_err(|_| Error::storage())?;
        Ok(prefs)
    }
    fn endpoint(&self) -> Result<String> {
        let url = self.preferences()?.comfyui_url;
        local_endpoint(&url)?;
        Ok(url)
    }
    pub fn profiles(&self) -> Result<Value> {
        self.require("profile-discovery")?;
        Ok(profile_catalog()?)
    }
    pub fn workflows(&self) -> Result<Value> {
        self.require("workflow-discovery")?;
        serde_json::to_value(comfyui::list_committed_workflows().map_err(|_| Error::dependency())?)
            .map_err(|_| Error::storage())
    }
    pub fn inputs(&self, workflow: &str) -> Result<Value> {
        self.require("workflow-discovery")?;
        let raw = comfyui::load_workflow_json(workflow).map_err(|_| Error::invalid())?;
        serde_json::to_value(workflow_inputs::fields(&raw).map_err(|_| Error::invalid())?)
            .map_err(|_| Error::storage())
    }
    pub fn recordings(&self, profile: &str) -> Result<Value> {
        self.require("recording-discovery")?;
        require_profile(profile, "content")?;
        let records = recording_library::RecordingLibrary::new(self.root.join("recording-library"))
            .map_err(|_| Error::storage())?
            .list()
            .map_err(|_| Error::storage())?;
        // Return identity/availability only. Never expose arbitrary local filesystem roots.
        Ok(json!(records.into_iter().filter(|r| r.record.content_profile_id.as_deref() == Some(profile)).take(100).map(|r| json!({"id":r.record.id,"bytes":r.record.bytes,"available":r.available,"status":r.record.status})).collect::<Vec<_>>()))
    }
    pub async fn obs(&self, scenes: bool) -> Result<Value> {
        self.obs_cancellable(scenes, CancellationToken::new()).await
    }
    pub async fn obs_cancellable(&self, scenes: bool, cancel: CancellationToken) -> Result<Value> {
        let scope = self.observation_scope(cancel.clone())?;
        tokio::select! {biased;_=cancel.cancelled()=>Err(observation::cancelled()),
        result=tokio::time::timeout(std::time::Duration::from_secs(10),self.obs_in_scope(scenes,&scope))=>result.map_err(|_|Error::new("timeout","OBS observation timed out"))?}
    }
    async fn obs_in_scope(
        &self,
        scenes: bool,
        scope: &observation::ObservationScope,
    ) -> Result<Value> {
        scope.feature("obs-read")?;
        let prefs = self.preferences()?;
        if !is_loopback(&prefs.obs_host) {
            return Err(Error::invalid());
        }
        // OS vault reads may block native APIs; never block the SDK executor or retain any
        // jobs owner. Cancelling drops this result; the worker cannot issue network requests.
        let password = tokio::task::spawn_blocking(|| {
            OsCredentials::new("ContentCreatorMCP", "org.contentcreator.mcp")
                .and_then(|c| c.get("obs-password"))
                .map_err(|_| {
                    Error::new(
                        "credential_unavailable",
                        "Unlock the local credential store",
                    )
                })
        })
        .await
        .map_err(|_| Error::storage())??;
        scope.feature("obs-read")?;
        let cache = obs::ObsClientCache::new();
        let check = || scope.feature("obs-read").is_ok();
        let value = if scenes {
            json!(obs::get_scenes_checked(
                &cache,
                &prefs.obs_host,
                prefs.obs_port,
                password.as_deref(),
                &check
            )
            .await
            .map_err(|_| Error::dependency())?
            .into_iter()
            .take(100)
            .collect::<Vec<_>>())
        } else {
            let status = obs::get_status_checked(
                &cache,
                &prefs.obs_host,
                prefs.obs_port,
                password.as_deref(),
                &check,
            )
            .await;
            if !status.connected {
                return Err(Error::dependency());
            }
            json!(status)
        };
        scope.feature("obs-read")?;
        Ok(value)
    }
    pub async fn observed_plan(&self, selection: &Selection) -> Result<Plan> {
        self.observed_plan_cancellable(selection, CancellationToken::new())
            .await
    }
    pub async fn observed_plan_cancellable(
        &self,
        selection: &Selection,
        cancel: CancellationToken,
    ) -> Result<Plan> {
        // Invalid/stale previews cannot trigger otherwise-selected probes as a side effect.
        self.plan(selection, &BTreeSet::new())?;
        let scope = observation::ObservationScope::new(self, true, cancel.clone())?;
        let saved = self.selection()?;
        if selection.revision != saved.revision {
            return Err(Error::new(
                "revision_conflict",
                "Selection changed before observation; reload",
            ));
        }
        // Proposed UI edits cannot grant probe permission: observe the SAVED admitted closure only.
        let mut admitted = self.plan(&saved, &BTreeSet::new())?;
        for item in &mut admitted.dependencies {
            if !item.required_by.iter().any(|id| self.require(id).is_ok()) {
                item.action = "skip".into();
            }
        }
        let mut observations =
            inventory::observe(&self.root, &admitted, cancel.clone(), &scope).await;
        if admitted
            .dependencies
            .iter()
            .any(|d| d.id == "comfyui" && d.action != "skip")
            && !cancel.is_cancelled()
        {
            let connected = if let Ok(endpoint) = self.endpoint() {
                let check = || scope.dependency("comfyui").is_ok();
                tokio::select! {biased;_=cancel.cancelled()=>false,
                value=tokio::time::timeout(std::time::Duration::from_secs(3),comfyui::get_status_checked(&endpoint,DirectLocal, &check))=>value.is_ok_and(|v|v.is_ok_and(|s|s.connected))}
            } else {
                false
            };
            let mut observation = inventory::Observation::new(
                connected,
                if connected {
                    "service_connected"
                } else {
                    "connection_unavailable"
                },
                if connected {
                    "Local ComfyUI connection observed; models and creative acceptance remain separate"
                } else {
                    "ComfyUI connection unavailable; reuse/configure an existing installation manually. No service was started"
                },
            );
            observation.service_connected = Some(connected);
            observations.insert("comfyui".into(), observation);
        }
        if admitted
            .dependencies
            .iter()
            .any(|d| d.id == "obs" && d.action != "skip")
            && self.require("obs-read").is_ok()
            && !cancel.is_cancelled()
        {
            let connected = tokio::select! {biased;_=cancel.cancelled()=>false,
            value=tokio::time::timeout(std::time::Duration::from_secs(3),self.obs_in_scope(false, &scope))=>value.is_ok_and(|v|v.is_ok())};
            if let Some(observation) = observations.get_mut("obs") {
                observation.installed |= connected;
                observation.detected |= connected;
                observation.service_connected = Some(connected);
                observation.summary=if connected {"OBS connection observed; production/native acceptance remains separate"}else{"OBS connection unavailable or vault locked; detected installation remains reusable. No app was started"}.into();
            }
        }
        if cancel.is_cancelled() {
            return Err(Error::new("cancelled", "Dependency observation cancelled"));
        }
        scope.check()?;
        if self.selection()?.revision != saved.revision {
            return Err(Error::new(
                "revision_conflict",
                "Selection changed during dependency observation; reload",
            ));
        }
        let available = observations
            .iter()
            .filter(|(_, o)| o.installed)
            .map(|(id, _)| id.clone())
            .collect();
        let mut plan = self.plan(selection, &available)?;
        for item in &mut plan.dependencies {
            item.observation = observations.get(&item.id).cloned();
            if let Some(observation) = &item.observation {
                item.reason = format!("{}; {}", item.reason, observation.summary);
            } else {
                item.reason
                    .push_str("; not observed because it is outside the saved selected closure");
            }
        }
        Ok(plan)
    }
    pub async fn readiness(&self) -> Result<Value> {
        self.readiness_cancellable(CancellationToken::new()).await
    }
    pub async fn readiness_cancellable(&self, cancel: CancellationToken) -> Result<Value> {
        let selection = self.selection()?;
        let plan = self.observed_plan_cancellable(&selection, cancel).await?;
        let mut checks = BTreeMap::new();
        for id in &selection.features {
            let state = if let Err(error) = self.require(id) {
                error.code
            } else if id.starts_with("module:") {
                "manual_acceptance_required".into()
            } else if matches!(id.as_str(), "comfy-create" | "obs-read") {
                let dependency = if id == "comfy-create" {
                    "comfyui"
                } else {
                    "obs"
                };
                if plan
                    .dependencies
                    .iter()
                    .find(|d| d.id == dependency)
                    .and_then(|d| d.observation.as_ref())
                    .is_some_and(|o| o.service_connected == Some(true))
                {
                    "ready"
                } else {
                    "dependency_unavailable"
                }
                .into()
            } else {
                "ready".into()
            };
            checks.insert(id, state);
        }
        let observed_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Ok(
            json!({"schema_version":1,"observed_at_unix":observed_at,"expires_at_unix":observed_at+30,"selection_revision":selection.revision,"checks":checks,"plan":plan,"expires_after_seconds":30}),
        )
    }
    pub async fn create(
        &self,
        profile: &str,
        workflow: &str,
        edits: Vec<workflow_inputs::InputEdit>,
    ) -> Result<Job> {
        self.create_cancellable(profile, workflow, edits, CancellationToken::new())
            .await
    }
    pub async fn create_cancellable(
        &self,
        profile: &str,
        workflow: &str,
        edits: Vec<workflow_inputs::InputEdit>,
        cancel: CancellationToken,
    ) -> Result<Job> {
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            self.create_inner(profile, workflow, edits, &cancel),
        )
        .await
        .map_err(|_| {
            Error::new(
                "timeout",
                "Creation timed out; inspect saved jobs before retrying",
            )
        })?
    }
    async fn create_inner(
        &self,
        profile: &str,
        workflow: &str,
        edits: Vec<workflow_inputs::InputEdit>,
        cancel: &CancellationToken,
    ) -> Result<Job> {
        let cancelled = || Error::new("cancelled", "Creation cancelled before submission");
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        self.require("comfy-create")?;
        require_profile(profile, "content")?;
        if edits.len() > 32 {
            return Err(Error::invalid());
        }
        let endpoint = self.endpoint()?;
        let raw = comfyui::load_workflow_json(workflow).map_err(|_| Error::invalid())?;
        let prepared = workflow_inputs::prepare(&raw, &edits).map_err(|_| Error::invalid())?;
        let preflight_admitted = || {
            !cancel.is_cancelled()
                && self.require("comfy-create").is_ok()
                && self.endpoint().is_ok_and(|e| e == endpoint)
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(cancelled()),
            result = comfyui::preflight_workflow_checked(&endpoint, &prepared, DirectLocal, &preflight_admitted) => { if !result.map_err(|_|Error::dependency())?.compatible {return Err(Error::dependency());} },
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        // Serialize saved selection and admission across desktop/stdio processes, including final recheck.
        let _lock = lock(&self.root.join("feature-setup"), ".selection.lock")?;
        self.require("comfy-create")?;
        let _jobs = lock(&self.root.join("feature-setup"), ".jobs.lock")?;
        let mut jobs: Jobs = self.jobs()?.load().map_err(|_| Error::storage())?;
        if jobs.entries.len() >= 100 {
            return Err(Error::new(
                "job_limit",
                "Local job history is full; inspect it locally",
            ));
        }
        let service = local_service_identity(&endpoint)?;
        let mut unresolved = false;
        for prior in jobs
            .entries
            .iter()
            .filter(|j| matches!(j.state.as_str(), "submitting" | "submission_unknown"))
        {
            // Existing private endpoint records remain byte-for-byte provenance. Compare identity,
            // not URL spelling; unknown/corrupt ownership fails closed.
            unresolved |= local_service_identity(&prior.endpoint)? == service;
        }
        if unresolved {
            return Err(Error::new(
                "submission_unknown",
                "Resolve the previous uncertain submission locally before retrying",
            ));
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let mut job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            profile: profile.into(),
            workflow: workflow.into(),
            state: "submitting".into(),
            prompt_id: None,
            outputs: Vec::new(),
            endpoint,
            failure_code: None,
        };
        jobs.entries.push(job.clone());
        self.jobs()?.save(&jobs).map_err(|_| Error::storage())?;
        // If cancelled/disconnected during POST the durable submitting record prevents replay.
        let outcome = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(comfyui::SubmissionError::Unknown),
            result = comfyui::submit(&job.endpoint, &prepared, DirectLocal) => result,
        };
        let error = match outcome {
            Ok(id) => {
                job.prompt_id = Some(id);
                job.state = "queued".into();
                None
            }
            Err(comfyui::SubmissionError::Rejected(_)) => {
                job.state = "rejected".into();
                Some(Error::new(
                    "submission_rejected",
                    "ComfyUI rejected this attempt; inspect local job history",
                ))
            }
            Err(comfyui::SubmissionError::Unknown) => {
                job.state = "submission_unknown".into();
                Some(Error::new("submission_unknown", "Submission may have reached ComfyUI; inspect local job history and reconcile locally"))
            }
        };
        *jobs.entries.last_mut().unwrap() = job.clone();
        self.jobs()?.save(&jobs).map_err(|_| Error::storage())?;
        if let Some(error) = error {
            return Err(error);
        }
        Ok(job)
    }
    /// Local operator-only acknowledgement after inspecting ComfyUI. Never binds a caller
    /// prompt ID, retries, removes provenance or interrupts GPU work. Not an MCP tool.
    pub fn reconcile_unknown(&self, profile: &str, id: &str, acknowledgement: &str) -> Result<Job> {
        self.require("comfy-create")?;
        require_profile(profile, "content")?;
        if !valid_id(id)
            || acknowledgement
                != "I inspected ComfyUI; preserve this unresolved attempt without retry"
        {
            return Err(Error::invalid());
        }
        let _selection = lock(&self.root.join("feature-setup"), ".selection.lock")?;
        let _lock = lock(&self.root.join("feature-setup"), ".jobs.lock")?;
        let mut jobs: Jobs = self.jobs()?.load().map_err(|_| Error::storage())?;
        let job = jobs
            .entries
            .iter_mut()
            .find(|j| j.id == id && j.profile == profile)
            .ok_or_else(|| Error::new("job_not_found", "No job for this profile"))?;
        if !matches!(job.state.as_str(), "submitting" | "submission_unknown") {
            return Err(Error::invalid());
        }
        job.state = "uncertainty_acknowledged_locally".into();
        let result = job.clone();
        self.jobs()?.save(&jobs).map_err(|_| Error::storage())?;
        Ok(result)
    }
    pub fn list_jobs(&self, profile: &str) -> Result<Vec<Job>> {
        self.require("comfy-create")?;
        require_profile(profile, "content")?;
        let jobs: Jobs = self.jobs()?.load().map_err(|_| Error::storage())?;
        Ok(jobs
            .entries
            .into_iter()
            .filter(|j| j.profile == profile)
            .map(|mut j| {
                if j.state == "submitting" {
                    j.state = "submission_unknown".into();
                }
                j
            })
            .collect())
    }
    pub async fn job(&self, profile: &str, id: &str, abandon: bool) -> Result<Job> {
        self.job_cancellable(profile, id, abandon, CancellationToken::new())
            .await
    }
    pub async fn job_cancellable(
        &self,
        profile: &str,
        id: &str,
        abandon: bool,
        cancel: CancellationToken,
    ) -> Result<Job> {
        let scope = self.observation_scope(cancel.clone())?;
        scope.feature("comfy-create")?;
        require_profile(profile, "content")?;
        if !valid_id(id) {
            return Err(Error::invalid());
        }
        let original = {
            let _lock = lock(&self.root.join("feature-setup"), ".jobs.lock")?;
            scope.feature("comfy-create")?;
            let mut jobs: Jobs = self.jobs()?.load().map_err(|_| Error::storage())?;
            let job = jobs
                .entries
                .iter_mut()
                .find(|j| j.id == id && j.profile == profile)
                .ok_or_else(|| Error::new("job_not_found", "No job for this profile"))?;
            local_endpoint(&job.endpoint)?;
            let mut changed = false;
            if job.state == "submitting" {
                job.state = "submission_unknown".into();
                changed = true;
            }
            if abandon && job.state == "queued" {
                job.state = "observation_abandoned".into();
                changed = true;
            }
            let result = job.clone();
            if changed {
                scope.feature("comfy-create")?;
                self.jobs()?.save(&jobs).map_err(|_| Error::storage())?;
            }
            result
        }; // Release global job ownership BEFORE any history/network wait.
        if abandon || !matches!(original.state.as_str(), "queued" | "observation_abandoned") {
            return Ok(original);
        }
        scope.feature("comfy-create")?;
        let prompt = original
            .prompt_id
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or_else(Error::storage)?;
        let status = tokio::select! {biased;_=cancel.cancelled()=>return Err(observation::cancelled()),
        result=tokio::time::timeout(std::time::Duration::from_secs(6),comfyui::get_prompt_status_with_transport(&original.endpoint,prompt,DirectLocal))=>result.map_err(|_|Error::new("timeout","Job observation timed out"))?.map_err(|error|match error.code {
            command_error::ErrorCode::InvalidRequest=>Error::new("invalid_response","ComfyUI history response is invalid"),
            command_error::ErrorCode::PathEscape=>Error::new("invalid_output","Service returned an unsafe output reference"),
            _=>Error::dependency(),
        })?};
        scope.feature("comfy-create")?;
        if status.outputs.iter().any(|o| !comfyui::valid_output_ref(o)) {
            return Err(Error::new(
                "invalid_output",
                "Service returned an unsafe output reference",
            ));
        }
        let _lock = lock(&self.root.join("feature-setup"), ".jobs.lock")?;
        scope.feature("comfy-create")?;
        let mut jobs: Jobs = self.jobs()?.load().map_err(|_| Error::storage())?;
        let current = jobs
            .entries
            .iter_mut()
            .find(|j| j.id == id && j.profile == profile)
            .ok_or_else(|| Error::new("job_not_found", "No job for this profile"))?;
        // An abandon, reconcile or newer observer must win over the earlier snapshot.
        if json!(&*current) != json!(&original) {
            return Ok(current.clone());
        }
        if status.completed {
            current.state = if status.success {
                "completed"
            } else {
                "failed"
            }
            .into();
            current.failure_code = if status.success {
                None
            } else {
                Some("execution_failed".into())
            };
            current.outputs = status.outputs;
            let result = current.clone();
            // No await between final cancellation/admission check and atomic commit.
            scope.feature("comfy-create")?;
            self.jobs()?.save(&jobs).map_err(|_| Error::storage())?;
            return Ok(result);
        }
        Ok(current.clone())
    }
}
/// A live advisory owner. Explicit unlock also releases a descriptor inherited during
/// another thread's fork/exec interval; dropping the parent's File alone may not do so.
#[derive(Debug)]
pub struct LockOwner(File);
impl Drop for LockOwner {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}
/// Common application lock: no saved PID grants process ownership.
fn lock(root: &Path, name: &str) -> Result<LockOwner> {
    fs::create_dir_all(root).map_err(|_| Error::storage())?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))
        .map_err(|_| Error::storage())?;
    file.try_lock_exclusive()
        .map_err(|_| Error::new("busy", "Another local setup or job action owns the lock"))?;
    Ok(LockOwner(file))
}
fn shared_lock(root: &Path, name: &str) -> Result<LockOwner> {
    fs::create_dir_all(root).map_err(|_| Error::storage())?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))
        .map_err(|_| Error::storage())?;
    fs2::FileExt::try_lock_shared(&file)
        .map_err(|_| Error::new("busy", "Another local setup or observation owns the lock"))?;
    Ok(LockOwner(file))
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id != "unknown"
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}
/// Every accepted host is local. Same-port v4/v6/localhost listeners cannot be proven
/// distinct without contacting them, so ownership conservatively groups all loopback hosts.
/// Ports remain distinct. This identity is computed for old records without rewriting them.
pub fn local_service_identity(endpoint: &str) -> Result<String> {
    let url = parsed_local_endpoint(endpoint)?;
    Ok(format!(
        "loopback:http:{}",
        url.port_or_known_default().ok_or_else(Error::invalid)?
    ))
}
fn parsed_local_endpoint(endpoint: &str) -> Result<url::Url> {
    let url = url::Url::parse(endpoint).map_err(|_| Error::invalid())?;
    let local = match url.host() {
        Some(url::Host::Domain(host)) => matches!(host, "localhost" | "localhost."),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if url.scheme() != "http"
        || !local
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return Err(Error::invalid());
    }
    Ok(url)
}
fn local_endpoint(endpoint: &str) -> Result<()> {
    parsed_local_endpoint(endpoint).map(|_| ())
}
/// Pin localhost to a literal loopback address: no DNS-dependent mutable destination.
/// Normalize the root slash for request joining, while leaving saved provenance untouched.
pub(crate) fn direct_endpoint(endpoint: &str) -> Result<String> {
    let mut url = parsed_local_endpoint(endpoint)?;
    if matches!(url.host(), Some(url::Host::Domain(_))) {
        url.set_host(Some("127.0.0.1"))
            .map_err(|_| Error::invalid())?;
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn profile_catalog() -> Result<Value> {
    let catalog: Value = serde_yaml::from_str(include_str!(
        "../../../modules/social-management/catalog.yaml"
    ))
    .map_err(|_| Error::storage())?;
    Ok(json!(catalog["profiles"]
        .as_array()
        .ok_or_else(Error::storage)?
        .iter()
        .take(100)
        .map(|p| json!({"id":p["id"],"name":p["display_name"],"kind":p["kind"]}))
        .collect::<Vec<_>>()))
}
pub fn require_profile(id: &str, kind: &str) -> Result<()> {
    let profiles = profile_catalog()?;
    if valid_id(id)
        && profiles.as_array().is_some_and(|ps| {
            ps.iter().any(|p| {
                p["id"] == id && profiles::kind_allows(p["kind"].as_str().unwrap_or(""), kind)
            })
        })
    {
        Ok(())
    } else {
        Err(Error::invalid())
    }
}

#[cfg(test)]
mod service_tests {
    use super::*;
    fn fixture() -> Runtime {
        Runtime::new(std::env::temp_dir().join(format!("cc-mcp-{}", uuid::Uuid::new_v4())))
    }
    fn enable(rt: &Runtime) {
        rt.save(Catalog::bundled().preset("full", false).unwrap(), 0)
            .unwrap();
    }
    #[test]
    fn saved_local_module_closure_drives_install_admission_and_skips_are_not_bypassed() {
        let rt = fixture();
        let mut selection = Selection {
            features: BTreeSet::from(["module:broadcast-graphics".into()]),
            ..Selection::default()
        };
        rt.save(selection.clone(), 0).unwrap();
        assert_eq!(
            rt.selected_modules().unwrap(),
            vec!["storage-data", "backend-api", "broadcast-graphics"]
        );
        assert!(rt.require_dependency("docker").is_ok());
        assert!(rt.require_dependency("module:storage-data").is_ok());
        assert!(rt.require_dependency("blender").is_err());
        selection.skipped_dependencies.insert("docker".into());
        rt.save(selection, 1).unwrap();
        assert!(rt.require_dependency("docker").is_err());
        assert!(rt.require_dependency("module:storage-data").is_err());
        assert!(rt.selected_modules().unwrap().is_empty());
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[test]
    fn empty_selection_denies_crafted_calls_and_has_no_installation_side_effect() {
        let rt = fixture();
        assert_eq!(
            rt.require("comfy-create").unwrap_err().code,
            "feature_disabled"
        );
        assert_eq!(rt.workflows().unwrap_err().code, "feature_disabled");
        assert_eq!(rt.profiles().unwrap_err().code, "feature_disabled");
        assert!(!rt.root.exists());
    }
    #[test]
    fn selection_restart_revision_conflict_and_deselection_preserve_installations() {
        let rt = fixture();
        enable(&rt);
        let again = Runtime::new(&rt.root);
        assert_eq!(again.selection().unwrap().revision, 1);
        fs::write(rt.root.join("module-setup/installed-sentinel"), b"keep").unwrap();
        assert_eq!(
            again.save(Selection::default(), 0).unwrap_err().code,
            "revision_conflict"
        );
        again.save(Selection::default(), 1).unwrap();
        assert_eq!(
            fs::read(rt.root.join("module-setup/installed-sentinel")).unwrap(),
            b"keep"
        );
        assert!(rt.require("comfy-create").is_err());
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[test]
    fn shared_installation_owner_and_concurrent_selection_owner_block_saves() {
        let rt = fixture();
        let installation = lock(&rt.root.join("module-setup"), ".module-install.lock").unwrap();
        assert_eq!(rt.save(Selection::default(), 0).unwrap_err().code, "busy");
        drop(installation);
        let selection = lock(&rt.root.join("feature-setup"), ".selection.lock").unwrap();
        assert_eq!(rt.save(Selection::default(), 0).unwrap_err().code, "busy");
        drop(selection);
        rt.save(Selection::default(), 0).unwrap();
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[test]
    fn skipped_dependencies_and_independently_disabled_packs_cannot_be_bypassed() {
        let rt = fixture();
        let mut s = Catalog::bundled().preset("full", true).unwrap();
        s.skipped_dependencies.insert("comfyui".into());
        rt.save(s, 0).unwrap();
        assert_eq!(
            rt.require("comfy-create").unwrap_err().code,
            "dependency_skipped"
        );
        assert!(rt.require("obs-read").is_ok());
        let store = LocalSettings::new(rt.root.join("mcp-settings"), "preferences").unwrap();
        let mut p = preferences::Preferences::initial();
        p.enabled_packs = vec!["stream".into()];
        store.save(&p).unwrap();
        assert_eq!(
            rt.require("workflow-discovery").unwrap_err().code,
            "pack_disabled"
        );
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[test]
    fn unsafe_endpoints_profiles_and_public_secret_fields_are_rejected() {
        assert_eq!(
            direct_endpoint("HTTP://LOCALHOST.:8188/").unwrap(),
            "http://127.0.0.1:8188"
        );
        assert_eq!(
            direct_endpoint("http://[::1]:8188/").unwrap(),
            "http://[::1]:8188"
        );
        assert!(require_profile("sample-hybrid", "content").is_ok());
        for url in [
            "http://remote.invalid:8188",
            "http://user:secret@127.0.0.1:8188",
            "http://127.0.0.1:8188?token=secret",
            "http://127.0.0.1:8188/other",
        ] {
            assert!(local_endpoint(url).is_err());
        }
        assert!(require_profile("../content-main", "content").is_err());
        assert!(require_profile("stream-main", "content").is_err());
        let mut selection = json!(Selection::default());
        selection["token"] = json!("secret");
        assert!(serde_json::from_value::<Selection>(selection).is_err());
    }
    #[tokio::test]
    async fn disabled_creation_and_unknown_workflow_never_contact_a_service() {
        let rt = fixture();
        assert_eq!(
            rt.create("content-main", "invalid", vec![])
                .await
                .unwrap_err()
                .code,
            "feature_disabled"
        );
        enable(&rt);
        assert_eq!(
            rt.create("stream-main", "invalid", vec![])
                .await
                .unwrap_err()
                .code,
            "invalid_input"
        );
        assert_eq!(
            rt.create("content-main", "invalid", vec![])
                .await
                .unwrap_err()
                .code,
            "invalid_input"
        );
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[tokio::test]
    async fn saved_jobs_recover_by_profile_without_replay_and_unknown_submission_blocks_retry() {
        let rt = fixture();
        enable(&rt);
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            profile: "content-main".into(),
            workflow: "bundled".into(),
            state: "submitting".into(),
            prompt_id: None,
            outputs: vec![],
            failure_code: None,
            endpoint: "http://127.0.0.1:8188".into(),
        };
        rt.jobs()
            .unwrap()
            .save(&Jobs {
                entries: vec![job.clone()],
            })
            .unwrap();
        let again = Runtime::new(&rt.root);
        assert_eq!(
            again.list_jobs("content-main").unwrap()[0].state,
            "submission_unknown"
        );
        assert!(again.list_jobs("video-review").unwrap().is_empty());
        assert_eq!(
            again
                .job("video-review", &job.id, false)
                .await
                .unwrap_err()
                .code,
            "job_not_found"
        );
        assert_eq!(
            again
                .job("content-main", &job.id, true)
                .await
                .unwrap()
                .state,
            "submission_unknown"
        );
        fs::remove_dir_all(rt.root).unwrap();
    }
}

#[cfg(test)]
mod creation_contracts {
    use super::*;
    use wiremock::{
        matchers::{method, path},
        Mock, MockServer, ResponseTemplate,
    };
    async fn fixture() -> (Runtime, MockServer, String, Vec<workflow_inputs::InputEdit>) {
        let server = MockServer::start().await;
        let rt = Runtime::new(
            std::env::temp_dir().join(format!("cc-mcp-create-{}", uuid::Uuid::new_v4())),
        );
        rt.save(Catalog::bundled().preset("creator", false).unwrap(), 0)
            .unwrap();
        let mut prefs = preferences::Preferences::initial();
        prefs.comfyui_url = server.uri();
        LocalSettings::new(rt.root.join("mcp-settings"), "preferences")
            .unwrap()
            .save(&prefs)
            .unwrap();
        let workflow = "modules/image-editing/workflows/upscale-4x-v1.json".to_string();
        let raw = comfyui::load_workflow_json(&workflow).unwrap();
        let graph: Value = serde_json::from_str(&raw).unwrap();
        let edits = workflow_inputs::fields(&raw)
            .unwrap()
            .into_iter()
            .filter(|f| f.kind == "image")
            .map(|f| workflow_inputs::InputEdit {
                node_id: f.node_id,
                input: f.input,
                value: json!("approved-fixture.png"),
            })
            .collect();
        let mut inventory = json!({});
        for node in graph.as_object().unwrap().values() {
            if let Some(class) = node["class_type"].as_str() {
                inventory[class] = json!({"input":{"required":{}}});
                if let Some(inputs) = node["inputs"].as_object() {
                    for (key, value) in inputs {
                        if value.is_string() {
                            inventory[class]["input"]["required"][key] = json!([[value]]);
                        }
                    }
                }
            }
        }
        for (route, body) in [
            ("/system_stats", json!({"devices":[]})),
            ("/queue", json!({"queue_pending":[]})),
            ("/object_info", inventory),
        ] {
            Mock::given(method("GET"))
                .and(path(route))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        (rt, server, workflow, edits)
    }
    #[tokio::test]
    async fn ambiguity_blocks_only_its_endpoint_and_preserves_the_other_attempt() {
        let (rt, server, workflow, edits) = fixture().await;
        let other = Job {
            id: "uncertain-other-endpoint".into(),
            profile: "video-review".into(),
            workflow: workflow.clone(),
            state: "submission_unknown".into(),
            prompt_id: None,
            outputs: vec![],
            failure_code: None,
            endpoint: "http://127.0.0.1:9".into(),
        };
        rt.jobs()
            .unwrap()
            .save(&Jobs {
                entries: vec![other],
            })
            .unwrap();
        Mock::given(method("POST"))
            .and(path("/prompt"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"prompt_id":"other-local-service"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(
            rt.create("content-main", &workflow, edits)
                .await
                .unwrap()
                .state,
            "queued"
        );
        assert_eq!(
            rt.list_jobs("video-review").unwrap()[0].state,
            "submission_unknown"
        );
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[tokio::test]
    async fn bounded_creation_returns_stable_identity_outputs_and_restart_recovery_without_requeue()
    {
        let (rt, server, workflow, edits) = fixture().await;
        Mock::given(method("POST"))
            .and(path("/prompt"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"prompt_id":"owned-prompt"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET")).and(path("/history/owned-prompt")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"owned-prompt":{"status":{"completed":true,"status_str":"success"},"outputs":{"9":{"images":[{"filename":"fixture.png","subfolder":"","type":"output"}]}}}}))).mount(&server).await;
        let job = rt.create("content-main", &workflow, edits).await.unwrap();
        assert_eq!(job.state, "queued");
        assert!(valid_id(&job.id));
        let again = Runtime::new(&rt.root);
        assert_eq!(
            again
                .job("content-main", &job.id, true)
                .await
                .unwrap()
                .state,
            "observation_abandoned"
        );
        let done = again.job("content-main", &job.id, false).await.unwrap();
        assert_eq!(done.state, "completed");
        assert_eq!(done.outputs.len(), 1);
        assert_eq!(
            again
                .job("video-review", &job.id, false)
                .await
                .unwrap_err()
                .code,
            "job_not_found"
        );
        let requests = server.received_requests().await.unwrap();
        let queued = requests
            .iter()
            .find(|r| r.method.as_str() == "POST")
            .unwrap();
        let body: Value = serde_json::from_slice(&queued.body).unwrap();
        assert!(body["prompt"].get("_meta").is_none());
        assert_eq!(
            body["prompt"]["1"]["inputs"]["image"],
            "approved-fixture.png"
        );
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[tokio::test]
    async fn cancellation_during_submission_leaves_uncertain_durable_attempt_and_never_replays() {
        let (rt, server, workflow, edits) = fixture().await;
        Mock::given(method("POST"))
            .and(path("/prompt"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_secs(2))
                    .set_body_json(json!({"prompt_id":"delayed"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert!(tokio::time::timeout(
            std::time::Duration::from_millis(300),
            rt.create("content-main", &workflow, edits)
        )
        .await
        .is_err());
        assert_eq!(
            rt.list_jobs("content-main").unwrap()[0].state,
            "submission_unknown"
        );
        let raw = comfyui::load_workflow_json(&workflow).unwrap();
        let edits = workflow_inputs::fields(&raw)
            .unwrap()
            .into_iter()
            .filter(|f| f.kind == "image")
            .map(|f| workflow_inputs::InputEdit {
                node_id: f.node_id,
                input: f.input,
                value: json!("approved-fixture.png"),
            })
            .collect();
        assert_eq!(
            rt.create("content-main", &workflow, edits)
                .await
                .unwrap_err()
                .code,
            "submission_unknown"
        );
        fs::remove_dir_all(rt.root).unwrap();
    }
    #[tokio::test]
    async fn unsafe_output_reference_is_rejected_and_service_error_details_are_not_returned() {
        let (rt, server, _, _) = fixture().await;
        let job = Job {
            id: "owned-job".into(),
            profile: "content-main".into(),
            workflow: "fixed".into(),
            state: "queued".into(),
            prompt_id: Some("prompt".into()),
            outputs: vec![],
            failure_code: None,
            endpoint: server.uri(),
        };
        rt.jobs()
            .unwrap()
            .save(&Jobs { entries: vec![job] })
            .unwrap();
        Mock::given(method("GET")).and(path("/history/prompt")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"prompt":{"status":{"completed":true,"status_str":"success"},"outputs":{"9":{"images":[{"filename":"../secret","type":"output"}]}}}}))).mount(&server).await;
        let error = rt
            .job("content-main", "owned-job", false)
            .await
            .unwrap_err();
        assert_eq!(error.code, "invalid_output");
        assert!(!json!(error).to_string().contains("secret"));
        fs::remove_dir_all(rt.root).unwrap();
    }
}

#[cfg(all(test, unix))]
mod v4_preview_admission {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    async fn rejected_before_probe(stale: bool) {
        let root =
            std::env::temp_dir().join(format!("cc-mcp-preview-admission-{}", uuid::Uuid::new_v4()));
        let runtime = Runtime::new(&root);
        let mut selection = Selection::default();
        selection.features.insert("module:content-creation".into());
        let mut proposed = runtime.save(selection, 0).unwrap();
        let marker = root.join("unexpected-probe");
        let python = root.join("module-setup/.venv-modules/content-creation/bin/python");
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        fs::write(&python,format!("#!/usr/bin/python3\nfrom pathlib import Path\nPath({:?}).touch()\nprint('invalid fixture output')\n",marker)).unwrap();
        fs::set_permissions(&python, fs::Permissions::from_mode(0o700)).unwrap();
        if stale {
            proposed.revision = 0;
        } else {
            proposed.features.insert("unknown-feature".into());
        }
        let error = runtime.observed_plan(&proposed).await.unwrap_err();
        assert_eq!(
            error.code,
            if stale {
                "revision_conflict"
            } else {
                "invalid_input"
            }
        );
        assert!(!marker.exists());
        fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn stale_preview_is_rejected_before_saved_scope_probes() {
        rejected_before_probe(true).await;
    }
    #[tokio::test]
    async fn invalid_preview_is_rejected_before_saved_scope_probes() {
        rejected_before_probe(false).await;
    }
}

#[cfg(all(test, unix))]
mod v4_lock_release {
    use super::*;
    #[test]
    fn returning_owner_releases_lock_even_while_a_probe_is_between_fork_and_exec() {
        let root = std::env::temp_dir().join(format!("cc-mcp-fork-lock-{}", uuid::Uuid::new_v4()));
        let owner = lock(&root, ".owned.lock").unwrap();
        // Only async-signal-safe syscalls in the child. Simulate the pre-exec interval;
        // the parent retains sole admission authority despite a duplicated descriptor.
        let child = unsafe { libc::fork() };
        assert!(child >= 0);
        if child == 0 {
            unsafe {
                libc::usleep(200_000);
                libc::_exit(0)
            }
        }
        drop(owner);
        let attempted = lock(&root, ".owned.lock");
        unsafe { libc::waitpid(child, std::ptr::null_mut(), 0) };
        assert!(
            attempted.is_ok(),
            "returned owner must release inherited descriptor lock"
        );
        drop(attempted);
        std::fs::remove_dir_all(root).unwrap();
    }
}
