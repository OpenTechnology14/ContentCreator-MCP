// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! Live read ownership and repeated admission checks for local observations.
use crate::{
    lock, preferences::Preferences, shared_lock, CancellationToken, Error, LockOwner, Result,
    Runtime,
};
use std::sync::Arc;

struct Owner {
    _install: Option<LockOwner>,
    _observation: LockOwner,
}
#[derive(Clone)]
pub struct ObservationScope {
    _owner: Arc<Owner>,
    runtime: Runtime,
    revision: u64,
    preferences: Preferences,
    pub(crate) cancel: CancellationToken,
}
impl ObservationScope {
    pub(crate) fn new(
        runtime: &Runtime,
        inventory: bool,
        cancel: CancellationToken,
    ) -> Result<Self> {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        // Every owner acquisition is nonblocking. Shared installer -> observation ordering;
        // no selection/jobs owner is held across a network wait. Saves use the same order.
        let install = if inventory {
            Some(shared_lock(
                &runtime.root.join("module-setup"),
                ".module-install.lock",
            )?)
        } else {
            None
        };
        let observation = shared_lock(&runtime.root.join("feature-setup"), ".observation.lock")?;
        let revision = runtime.selection()?.revision;
        let preferences = runtime.preferences()?;
        let value = Self {
            _owner: Arc::new(Owner {
                _install: install,
                _observation: observation,
            }),
            runtime: runtime.clone(),
            revision,
            preferences,
            cancel,
        };
        value.check()?;
        Ok(value)
    }
    pub fn check(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err(cancelled());
        }
        if self.runtime.selection()?.revision != self.revision {
            return Err(Error::new(
                "revision_conflict",
                "Selection changed during observation; reload",
            ));
        }
        let p = self.runtime.preferences()?;
        if p.enabled_packs != self.preferences.enabled_packs
            || p.obs_host != self.preferences.obs_host
            || p.obs_port != self.preferences.obs_port
            || p.comfyui_url != self.preferences.comfyui_url
        {
            return Err(Error::new(
                "observation_revoked",
                "Connection or workspace admission changed during observation",
            ));
        }
        Ok(())
    }
    pub fn feature(&self, id: &str) -> Result<()> {
        self.check()?;
        self.runtime.require(id)
    }
    pub(crate) fn dependency(&self, id: &str) -> Result<()> {
        self.check()?;
        self.runtime.require_dependency(id)
    }
}
pub(crate) fn cancelled() -> Error {
    Error::new("cancelled", "Local observation cancelled")
}
impl Runtime {
    pub fn observation_scope(&self, cancel: CancellationToken) -> Result<ObservationScope> {
        ObservationScope::new(self, false, cancel)
    }
    /// Native preference/credential writes participate in observation revocation. No waiting:
    /// a busy result means the save was NOT applied and may be retried after observation.
    pub fn observation_write_owner(&self) -> Result<LockOwner> {
        lock(&self.root.join("feature-setup"), ".observation.lock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    #[test]
    fn inventory_read_owner_excludes_installers_and_writers_without_holding_jobs_or_selection() {
        let root = std::env::temp_dir().join(format!("cc-mcp-scope-{}", uuid::Uuid::new_v4()));
        let runtime = Runtime::new(&root);
        runtime
            .save(crate::catalog::Selection::default(), 0)
            .unwrap();
        let scope = ObservationScope::new(&runtime, true, CancellationToken::new()).unwrap();
        let install = OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join("module-setup/.module-install.lock"))
            .unwrap();
        assert!(fs2::FileExt::try_lock_exclusive(&install).is_err());
        assert_eq!(runtime.observation_write_owner().unwrap_err().code, "busy");
        drop(lock(&root.join("feature-setup"), ".selection.lock").unwrap());
        drop(lock(&root.join("feature-setup"), ".jobs.lock").unwrap());
        drop(scope);
        assert!(fs2::FileExt::try_lock_exclusive(&install).is_ok());
        drop(install);
        std::fs::remove_dir_all(root).unwrap();
    }
}
