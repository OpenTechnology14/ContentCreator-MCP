// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! A process group created atomically with spawn, never an adopted/persisted PID.
//! Unsupported platforms fail closed before spawning until equivalent containment exists.
#[cfg(unix)]
use std::{io, time::Duration};
#[cfg(unix)]
use tokio::process::{Child, Command};

#[cfg(unix)]
pub(crate) struct OwnedProbe {
    pub child: Child,
    group: Option<libc::pid_t>,
    // Retain read ownership until the owned group has received cleanup, including task abort.
    _scope: Option<crate::observation::ObservationScope>,
}
#[cfg(unix)]
impl OwnedProbe {
    pub fn spawn(
        command: &mut Command,
        scope: Option<&crate::observation::ObservationScope>,
    ) -> io::Result<Self> {
        command.process_group(0).kill_on_drop(true);
        let child = command.spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("missing child identity"))?
            as libc::pid_t;
        Ok(Self {
            child,
            group: Some(pid),
            _scope: scope.cloned(),
        })
    }
    fn stop_group(&mut self) {
        if let Some(group) = self.group.take() {
            // The direct child has not been reaped: its PID/group identity cannot be reused.
            // Synchronous cleanup is required when an async future is dropped/aborted.
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
    }
    pub async fn finish(&mut self) -> io::Result<std::process::ExitStatus> {
        let pid = self
            .group
            .ok_or_else(|| io::Error::other("missing live group"))?;
        loop {
            let finished = {
                let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                let result = unsafe {
                    libc::waitid(
                        libc::P_PID,
                        pid as libc::id_t,
                        &mut info,
                        libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
                    )
                };
                if result != 0 {
                    return Err(io::Error::last_os_error());
                }
                info.si_signo != 0
            };
            if finished {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Parent exit alone is insufficient: descendants may still work or own stdout.
        // Signal BEFORE wait/reap; disarm before reaping so Drop never signals a reused ID.
        self.stop_group();
        self.child.wait().await
    }
}
#[cfg(unix)]
impl Drop for OwnedProbe {
    fn drop(&mut self) {
        self.stop_group();
    }
}
