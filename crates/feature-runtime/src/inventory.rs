// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! Selected-closure, read-only dependency observations. No installers, shell, daemon/app
//! startup, caller roots or raw process output in public DTOs. Presence never certifies operation.
use crate::{catalog::Plan, observation::ObservationScope, CancellationToken};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
include!(concat!(env!("OUT_DIR"), "/module_requirements.rs"));
const PACKAGE_PROBE: &str = include_str!("../../../scripts/setup/module_package_probe.py");
const MAX_BYTES: usize = 32768;

#[derive(Clone, Debug, Serialize)]
pub struct Observation {
    pub installed: bool,
    pub detected: bool,
    pub service_connected: Option<bool>,
    pub state: String,
    pub summary: String,
    pub operational: &'static str,
}
impl Observation {
    pub(crate) fn new(installed: bool, state: &str, summary: &str) -> Self {
        Self {
            installed,
            detected: installed,
            service_connected: None,
            state: state.into(),
            summary: summary.into(),
            operational: "not_verified",
        }
    }
}
#[derive(Debug)]
enum Probe {
    Missing,
    Timeout,
    Cancelled,
    Invalid,
    Revoked,
    #[cfg(not(unix))]
    Unsupported,
    Output(String),
}
/// Only fixed argv from this module reaches this runner. stdout is capped; stderr is discarded
/// rather than exposing dependency paths, environment values or exception text to clients.
#[cfg(test)]
async fn probe(
    executable: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    cancel: &CancellationToken,
) -> Probe {
    probe_scoped(executable, args, input, cancel, None, "").await
}
async fn probe_scoped(
    executable: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    cancel: &CancellationToken,
    scope: Option<&ObservationScope>,
    dependency: &str,
) -> Probe {
    if cancel.is_cancelled() {
        return Probe::Cancelled;
    }
    if scope.is_some_and(|s| s.dependency(dependency).is_err()) {
        return Probe::Revoked;
    }
    #[cfg(not(unix))]
    {
        let _ = (executable, args, input);
        return Probe::Unsupported;
    }
    #[cfg(unix)]
    {
        let mut command = Command::new(executable);
        // Allowlist instead of enumerating dangerous variables: no PIP_*, PYTHON*,
        // __PYVENV_LAUNCHER__, PY_* launcher, loader/preload, config/plugin/log roots.
        command.env_clear();
        // PATH is needed only to resolve the fixed discoverable tool names/wrappers.
        // Exact managed-interpreter probes have no child-tool PATH requirement.
        if !executable.is_absolute() {
            if let Some(path) = std::env::var_os("PATH") {
                command.env("PATH", path);
            }
        }
        // pip --isolated alone still loads global/site config. Fixed devnull disables ALL files.
        command.env("PIP_CONFIG_FILE", "/dev/null");
        command
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut owned = match crate::probe_process::OwnedProbe::spawn(&mut command, scope) {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Probe::Missing,
            Err(_) => return Probe::Invalid,
        };
        let mut output = owned
            .child
            .stdout
            .take()
            .unwrap()
            .take((MAX_BYTES + 1) as u64);
        let action = async {
            if let Some(bytes) = input {
                if let Some(mut stdin) = owned.child.stdin.take() {
                    stdin.write_all(bytes).await.map_err(|_| ())?;
                }
            }
            let read = async {
                let mut bytes = Vec::new();
                output.read_to_end(&mut bytes).await.map_err(|_| ())?;
                if bytes.len() > MAX_BYTES {
                    return Err(());
                }
                Ok(bytes)
            };
            let finish = async {
                let status = owned.finish().await.map_err(|_| ())?;
                if !status.success() {
                    return Err(());
                }
                Ok(())
            };
            let (bytes, ()) = tokio::try_join!(read, finish)?;
            String::from_utf8(bytes).map_err(|_| ())
        };
        let result = tokio::select! {biased;_=cancel.cancelled()=>Probe::Cancelled,
        value=tokio::time::timeout(Duration::from_secs(2),action)=>match value {Err(_)=>Probe::Timeout,Ok(Err(_))=>Probe::Invalid,Ok(Ok(text))=>Probe::Output(text)}};
        // Drop synchronously signals the owned group on every path, including task abort.
        drop(owned);
        result
    }
}
fn missing_or_failure(value: Probe) -> Observation {
    let detected = match &value {
        Probe::Missing | Probe::Cancelled | Probe::Revoked => false,
        #[cfg(not(unix))]
        Probe::Unsupported => false,
        _ => true,
    };
    let mut result = match value {
        Probe::Missing => Observation::new(
            false,
            "missing",
            "Not detected in the existing setup locations; install or configure locally",
        ),
        Probe::Timeout => Observation::new(
            false,
            "timed_out",
            "Read-only dependency observation timed out; retry inspection before installing",
        ),
        Probe::Cancelled => Observation::new(
            false,
            "cancelled",
            "Observation cancelled; no installation or startup was requested",
        ),
        Probe::Revoked => Observation::new(false,"revoked","Saved feature, dependency or workspace admission changed; no further probes were started"),
        #[cfg(not(unix))]
        Probe::Unsupported => Observation::new(false,"unsupported_observation","Safe owned process-tree containment is unavailable on this platform; inspect this dependency manually"),
        _ => Observation::new(
            false,
            "unhealthy",
            "Dependency probe failed or returned invalid output; inspect or repair locally",
        ),
    };
    result.detected = detected;
    result
}
fn candidates(id: &str) -> Vec<(PathBuf, Vec<&'static str>)> {
    let mut names: Vec<PathBuf> = match id {
        "python" => vec![
            "python3.12".into(),
            "python3.11".into(),
            "python3".into(),
            "python".into(),
        ],
        "ffmpeg" => vec!["ffmpeg".into()],
        "docker" => vec!["docker".into()],
        "blender" => vec!["blender".into()],
        "krita" => vec!["krita".into()],
        _ => vec![],
    };
    #[cfg(target_os = "macos")]
    {
        if id == "blender" {
            names.push("/Applications/Blender.app/Contents/MacOS/Blender".into());
        }
        if id == "krita" {
            names.push("/Applications/krita.app/Contents/MacOS/krita".into());
        }
        if matches!(id, "python" | "ffmpeg" | "docker") {
            for prefix in ["/opt/homebrew/bin", "/usr/local/bin"] {
                names.push(Path::new(prefix).join(if id == "python" { "python3.12" } else { id }));
            }
        }
        if id == "docker" {
            names.push("/Applications/Docker.app/Contents/Resources/bin/docker".into());
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(programs) = std::env::var_os("ProgramFiles") {
            let suffix = match id {
                "python" => Some("Python312/python.exe"),
                "krita" => Some("Krita (x64)/bin/krita.exe"),
                "docker" => Some("Docker/Docker/resources/bin/docker.exe"),
                _ => None,
            };
            if let Some(suffix) = suffix {
                names.push(PathBuf::from(programs).join(suffix));
            }
        }
        if id == "python" {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                names.push(PathBuf::from(local).join("Programs/Python/Python312/python.exe"));
            }
        }
    }
    #[cfg(target_os = "windows")]
    if id == "ffmpeg" {
        for key in ["LOCALAPPDATA", "ProgramFiles"] {
            if let Some(root) = std::env::var_os(key) {
                for suffix in [
                    "Microsoft/WinGet/Links/ffmpeg.exe",
                    "WinGet/Links/ffmpeg.exe",
                ] {
                    names.push(PathBuf::from(&root).join(suffix));
                }
            }
        }
    }
    let mut result: Vec<_> = names.into_iter().map(|p| (p, vec![])).collect();
    #[cfg(target_os = "windows")]
    if id == "python" {
        result.insert(0, ("py".into(), vec!["-3.12"]));
        result.insert(1, ("py".into(), vec!["-3.11"]));
    }
    result
}
fn obs_present() -> bool {
    let path_present = std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|dir| {
            ["obs", "obs64", "obs.exe", "obs64.exe"]
                .iter()
                .any(|name| dir.join(name).is_file())
        })
    });
    #[cfg(target_os = "macos")]
    let standard = Path::new("/Applications/OBS.app").is_dir();
    #[cfg(target_os = "windows")]
    let standard = std::env::var_os("ProgramFiles").is_some_and(|p| {
        PathBuf::from(p)
            .join("obs-studio/bin/64bit/obs64.exe")
            .is_file()
    });
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let standard = false;
    path_present || standard
}
async fn tool(
    id: &str,
    cancel: &CancellationToken,
    scope: Option<&ObservationScope>,
) -> Observation {
    if matches!(id, "blender" | "krita") {
        let found = candidates(id).iter().any(|(p, _)| {
            if p.is_absolute() {
                p.is_file()
            } else {
                std::env::var_os("PATH").is_some_and(|v| {
                    std::env::split_paths(&v).any(|dir| {
                        dir.join(p).is_file()
                            || (cfg!(windows) && dir.join(format!("{}.exe", p.display())).is_file())
                    })
                })
            }
        });
        return Observation::new(found,if found {"presence_only"}else{"missing"},"Application presence checked without launching it; integration/version/native acceptance remains separate");
    }
    let mut failure = Probe::Missing;
    for (path, mut prefix) in candidates(id) {
        if path.is_absolute() && !path.is_file() {
            continue;
        }
        let args: Vec<&str> = if id == "python" {
            vec![
                "-I",
                "-B",
                "-c",
                "import sys; assert sys.version_info >= (3,11); print(sys.executable)",
            ]
        } else if id == "ffmpeg" {
            vec!["-version"]
        } else {
            vec!["--version"]
        };
        prefix.extend(args);
        match probe_scoped(&path, &prefix, None, cancel, scope, id).await {
            Probe::Output(text) => {
                let valid = if id == "python" {
                    let p = Path::new(text.trim());
                    text.trim().len() < 2048 && p.is_absolute() && p.is_file()
                } else {
                    text.lines().next().is_some_and(|s| {
                        let s = s.to_ascii_lowercase();
                        s.len() < 512
                            && s.starts_with(match id {
                                "ffmpeg" => "ffmpeg version ",
                                "docker" => "docker version ",
                                "blender" => "blender ",
                                _ => "krita ",
                            })
                            && s.chars().any(|c| c.is_ascii_digit())
                    })
                };
                if !valid {
                    failure = Probe::Invalid;
                    continue;
                }
                let mut result = Observation::new(
                    true,
                    "installed",
                    "Tool version observed; operational/native acceptance remains separate",
                );
                if id == "docker" {
                    result.service_connected = Some(
                        matches!(probe_scoped(&path,&["--context","default","version","--format","{{.Server.Version}}"],None,cancel,scope,id).await,Probe::Output(ref s) if s.trim().len()<128&&s.trim().starts_with(|c:char|c.is_ascii_digit())),
                    );
                    if result.service_connected == Some(false) {
                        result.summary="Docker CLI detected; daemon connection unverified or unavailable. No daemon was started".into();
                    }
                }
                return result;
            }
            Probe::Cancelled => return missing_or_failure(Probe::Cancelled),
            Probe::Revoked => return missing_or_failure(Probe::Revoked),
            value => {
                if !matches!(value, Probe::Missing) {
                    failure = value;
                }
            }
        }
    }
    missing_or_failure(failure)
}
async fn module(
    root: &Path,
    id: &str,
    cancel: &CancellationToken,
    scope: Option<&ObservationScope>,
) -> Observation {
    let Some((_, declarations)) = MODULE_REQUIREMENTS.iter().find(|(name, _)| *name == id) else {
        return missing_or_failure(Probe::Invalid);
    };
    let declarations: Vec<String> =
        serde_json::from_str(declarations).expect("compiled declarations");
    if declarations.is_empty() {
        return Observation::new(false,"manual","This module has no Python installation recipe; follow its manual/native acceptance guide");
    }
    let path = root
        .join("module-setup/.venv-modules")
        .join(id)
        .join(if cfg!(windows) {
            "Scripts/python.exe"
        } else {
            "bin/python"
        });
    if !path.is_file() {
        return Observation::new(false,"missing","Selected module's managed environment is missing; global package presence does not satisfy its recipe");
    }
    // Read the same managed environment only while no installer/save owns it exclusively.
    // Do not create or rewrite coordination state during an observation.
    let _owner_lock = match std::fs::OpenOptions::new()
        .read(true)
        .open(root.join("module-setup/.module-install.lock"))
    {
        Ok(file) => {
            if fs2::FileExt::try_lock_shared(&file).is_err() {
                return Observation::new(false,"busy","A local setup owner is changing the managed environment; retry observation after it finishes");
            }
            crate::LockOwner(file)
        }
        Err(_) => return Observation::new(
            false,
            "ownership_unverified",
            "Managed setup ownership cannot be verified; save local selection and retry inspection",
        ),
    };
    let input = serde_json::to_vec(&declarations).unwrap();
    let dependency = format!("module:{id}");
    let value = probe_scoped(
        &path,
        &["-I", "-B", "-c", PACKAGE_PROBE],
        Some(&input),
        cancel,
        scope,
        &dependency,
    )
    .await;
    match value {
        Probe::Output(text) => {
            let valid = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .is_some_and(|rows| {
                    rows.len() == declarations.len()
                        && rows.iter().zip(&declarations).all(|(row, decl)| {
                            row["declaration"] == *decl
                                && row["matches"] == true
                                && row["package"].is_string()
                                && match row["applies"].as_bool() {
                                    Some(true) => row["version"].is_string(),
                                    Some(false) => row["version"].is_null(),
                                    None => false,
                                }
                        })
                });
            if !valid {
                return missing_or_failure(Probe::Invalid);
            }
            match probe_scoped(&path,&["-I","-B","-m","pip","--isolated","--disable-pip-version-check","--no-cache-dir","--no-input","--require-virtualenv","check"],None,cancel,scope,&dependency).await {
                Probe::Output(text) if text.trim()=="No broken requirements found."=>Observation::new(true,"dependencies_installed","Selected managed package versions and consistency checked; full module/native acceptance remains open"),
                value=>missing_or_failure(value),
            }
        }
        value => missing_or_failure(value),
    }
}
/// Bounded concurrency and total budget. Only dependency IDs in the saved admitted closure
/// reach fixed probes; unselected/skipped dependencies never execute or start anything.
pub(crate) async fn observe(
    root: &Path,
    plan: &Plan,
    cancel: CancellationToken,
    scope: &ObservationScope,
) -> BTreeMap<String, Observation> {
    observe_bounded(root, plan, cancel, scope, Duration::from_secs(15)).await
}
async fn observe_bounded(
    root: &Path,
    plan: &Plan,
    cancel: CancellationToken,
    scope: &ObservationScope,
    budget: Duration,
) -> BTreeMap<String, Observation> {
    let mut result = BTreeMap::new();
    let mut tasks = tokio::task::JoinSet::new();
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
    for item in plan.dependencies.iter().filter(|d| d.action != "skip") {
        let id = item.id.clone();
        let root = root.to_owned();
        let ct = cancel.clone();
        let slots = slots.clone();
        let scope = scope.clone();
        tasks.spawn(async move {let _permit=tokio::select!{biased;_=ct.cancelled()=>return (id,missing_or_failure(Probe::Cancelled)),p=slots.acquire_owned()=>p.ok()};
            // Retain owner across queued tasks and cleanup on abort. Check after permit wait.
            if scope.dependency(&id).is_err(){return (id,missing_or_failure(Probe::Revoked));}
            let observation=if let Some(module_id)=id.strip_prefix("module:"){module(&root,module_id,&ct,Some(&scope)).await}
                else if matches!(id.as_str(),"python"|"ffmpeg"|"docker"|"blender"|"krita"){tool(&id,&ct,Some(&scope)).await}
                else if id=="obs" {Observation::new(obs_present(),"presence_only","OBS presence checked without launching it; connection and native acceptance are separate")}
                else if id=="local-network" {Observation::new(true,"local","Direct local transport; no installation required")}
                else {Observation::new(false,"manual","Application/service presence requires its existing local setup and connection checks")};
            (id,observation)
        });
    }
    let deadline = tokio::time::sleep(budget);
    tokio::pin!(deadline);
    while !tasks.is_empty() {
        tokio::select! {biased;_=cancel.cancelled()=>break,_=&mut deadline=>break,value=tasks.join_next()=>if let Some(Ok((id,observation)))=value{result.insert(id,observation);}}
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    for item in &plan.dependencies {
        result.entry(item.id.clone()).or_insert_with(||Observation::new(false,if item.action=="skip"{"skipped"}else{"not_observed"},"Skipped, cancelled or observation budget exhausted; no installation or startup was requested"));
    }
    result
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn script(body: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("cc-mcp-observer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("probe");
        std::fs::write(&path, format!("#!/usr/bin/python3\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        (root, path)
    }
    #[test]
    fn revoked_admission_never_reports_detected_or_installed_dependency_evidence() {
        let result = missing_or_failure(Probe::Revoked);
        assert!(!result.detected);
        assert!(!result.installed);
        assert_eq!(result.state, "revoked");
    }
    #[tokio::test]
    async fn probe_bounds_output_timeout_and_cancellation_without_returning_process_text() {
        let (root, path) = script("print('private-marker' * 10000)");
        assert!(matches!(
            probe(&path, &[], None, &CancellationToken::new()).await,
            Probe::Invalid
        ));
        std::fs::write(&path, "#!/usr/bin/python3\nimport time; time.sleep(20)\n").unwrap();
        let start = std::time::Instant::now();
        assert!(matches!(
            probe(&path, &[], None, &CancellationToken::new()).await,
            Probe::Timeout
        ));
        assert!(start.elapsed() < Duration::from_secs(5));
        let cancel = CancellationToken::new();
        let other = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            other.cancel();
        });
        assert!(matches!(
            probe(&path, &[], None, &cancel).await,
            Probe::Cancelled
        ));
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        std::fs::write(
            &path,
            format!(
                "#!/usr/bin/python3\nfrom pathlib import Path; Path({:?}).touch()\n",
                root.join("must-not-exist")
            ),
        )
        .unwrap();
        assert!(matches!(
            probe(&path, &[], None, &cancelled).await,
            Probe::Cancelled
        ));
        assert!(!root.join("must-not-exist").exists());
        assert!(!serde_json::to_string(&missing_or_failure(Probe::Invalid))
            .unwrap()
            .contains("private-marker"));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn proposed_unsaved_features_do_not_authorize_managed_environment_probes() {
        let (root, _) = script("print('not used')");
        let environment = root.join("module-setup/.venv-modules/content-creation/bin");
        std::fs::create_dir_all(&environment).unwrap();
        let path = environment.join("python");
        std::fs::write(
            &path,
            format!(
                "#!/usr/bin/python3\nfrom pathlib import Path; Path({:?}).touch()\n",
                root.join("unexpected-probe")
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let runtime = crate::Runtime::new(&root);
        let mut proposed = crate::catalog::Selection::default();
        proposed.features.insert("module:content-creation".into());
        let plan = runtime.observed_plan(&proposed).await.unwrap();
        assert!(plan.dependencies.iter().all(|d| d.observation.is_none()));
        assert!(!root.join("unexpected-probe").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn managed_observation_respects_installer_owner_without_starting_interpreter() {
        let (root, _) = script("print('not used')");
        let runtime = crate::Runtime::new(&root);
        let mut selected = crate::catalog::Selection::default();
        selected.features.insert("module:content-creation".into());
        runtime.save(selected, 0).unwrap();
        let environment = root.join("module-setup/.venv-modules/content-creation/bin");
        std::fs::create_dir_all(&environment).unwrap();
        let path = environment.join("python");
        std::fs::write(
            &path,
            format!(
                "#!/usr/bin/python3\nfrom pathlib import Path; Path({:?}).touch()\n",
                root.join("unexpected-owner-probe")
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let owner = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join("module-setup/.module-install.lock"))
            .unwrap();
        fs2::FileExt::try_lock_exclusive(&owner).unwrap();
        let observation = module(&root, "content-creation", &CancellationToken::new(), None).await;
        assert_eq!(observation.state, "busy");
        assert!(!observation.installed);
        assert!(!root.join("unexpected-owner-probe").exists());
        drop(owner);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn descendants_are_cleaned_on_success_timeout_cancel_abort_invalid_and_output_limit() {
        for mode in ["success", "timeout", "cancel", "abort", "invalid", "output"] {
            let (root, path) = script("print('unused')");
            let marker = root.join("descendant-late");
            let entered = root.join("entered");
            let delay = if mode == "timeout" { 2.8 } else { 1.0 };
            let child = format!(
                "import time;from pathlib import Path;time.sleep({delay});Path({:?}).touch()",
                marker
            );
            let tail = match mode {
                "success" => "print('ok')",
                "invalid" => "sys.stdout.buffer.write(bytes([255]))",
                "output" => "print('x'*40000)",
                _ => "time.sleep(20)",
            };
            std::fs::write(&path,format!("#!/usr/bin/python3\nimport subprocess,sys,time\nfrom pathlib import Path\nsubprocess.Popen([sys.executable,'-c',{:?}])\nPath({:?}).touch()\n{}\n",child,entered,tail)).unwrap();
            let cancel = CancellationToken::new();
            let token = cancel.clone();
            let executable = path.clone();
            let task = tokio::spawn(async move { probe(&executable, &[], None, &token).await });
            for _ in 0..100 {
                if entered.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(entered.exists(), "{mode}");
            if mode == "cancel" {
                cancel.cancel();
            }
            if mode == "abort" {
                task.abort();
                assert!(task.await.unwrap_err().is_cancelled());
            } else {
                let value = task.await.unwrap();
                match mode {
                    "success" => assert!(matches!(value,Probe::Output(ref s) if s.trim()=="ok")),
                    "timeout" => assert!(matches!(value, Probe::Timeout)),
                    "cancel" => assert!(matches!(value, Probe::Cancelled)),
                    _ => assert!(matches!(value, Probe::Invalid)),
                };
            }
            tokio::time::sleep(Duration::from_millis(1100)).await;
            assert!(!marker.exists(), "descendant survived {mode}");
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    #[tokio::test]
    async fn cancelling_one_tree_preserves_another_probe_and_foreign_process() {
        let (root, path) = script("import time;print('other');time.sleep(.6)");
        let foreign = root.join("foreign");
        let mut outside = Command::new("/usr/bin/python3")
            .args([
                "-c",
                &format!(
                    "import time;from pathlib import Path;time.sleep(.5);Path({:?}).touch()",
                    foreign
                ),
            ])
            .spawn()
            .unwrap();
        let other_path = path.clone();
        let other =
            tokio::spawn(
                async move { probe(&other_path, &[], None, &CancellationToken::new()).await },
            );
        let (cancel_root, cancel_path) = script("import time;time.sleep(20)");
        let token = CancellationToken::new();
        let cloned = token.clone();
        let cancelled = tokio::spawn(async move { probe(&cancel_path, &[], None, &cloned).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        token.cancel();
        assert!(matches!(cancelled.await.unwrap(), Probe::Cancelled));
        assert!(matches!(other.await.unwrap(),Probe::Output(ref s) if s.trim()=="other"));
        assert!(outside.wait().await.unwrap().success());
        assert!(foreign.exists());
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(cancel_root).unwrap();
    }

    #[tokio::test]
    async fn queued_dependency_tasks_and_second_stages_recheck_pack_admission() {
        let (root, _) = script("print('unused')");
        let runtime = crate::Runtime::new(&root);
        let ids: Vec<_> = MODULE_REQUIREMENTS
            .iter()
            .filter(|(_, d)| *d != "[]")
            .take(6)
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(ids.len(), 6);
        let mut selected = crate::catalog::Selection::default();
        for id in &ids {
            selected.features.insert(format!("module:{id}"));
        }
        runtime.save(selected, 0).unwrap();
        let release = root.join("release");
        for id in &ids {
            let python = root
                .join("module-setup/.venv-modules")
                .join(id)
                .join("bin/python");
            std::fs::create_dir_all(python.parent().unwrap()).unwrap();
            let body=format!("#!/usr/bin/python3\nimport sys,time,json\nfrom pathlib import Path\nPath({:?}).touch()\nwhile not Path({:?}).exists():time.sleep(.01)\nprint(json.dumps([{{'declaration':d,'package':'fixture','applies':True,'version':'1','matches':True}} for d in json.load(sys.stdin)]))\n",root.join(format!("entered-{id}")),release);
            std::fs::write(&python, body).unwrap();
            std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let plan = Plan {
            dependencies: ids
                .iter()
                .map(|id| crate::catalog::PlanItem {
                    id: format!("module:{id}"),
                    name: id.to_string(),
                    action: "install".into(),
                    required_by: vec![format!("module:{id}")],
                    reason: String::new(),
                    guidance: String::new(),
                    size_bytes: None,
                    observation: None,
                })
                .collect(),
            blocked_features: Default::default(),
        };
        let scope = ObservationScope::new(&runtime, true, CancellationToken::new()).unwrap();
        let task_scope = scope.clone();
        let task_root = root.clone();
        let task = tokio::spawn(async move {
            observe(&task_root, &plan, CancellationToken::new(), &task_scope).await
        });
        for _ in 0..100 {
            if ids
                .iter()
                .filter(|id| root.join(format!("entered-{id}")).exists())
                .count()
                == 4
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            ids.iter()
                .filter(|id| root.join(format!("entered-{id}")).exists())
                .count(),
            4
        );
        assert_eq!(
            runtime
                .save(runtime.selection().unwrap(), 1)
                .unwrap_err()
                .code,
            "busy"
        );
        let mut prefs = crate::preferences::Preferences::initial();
        prefs.enabled_packs = vec!["stream".into()];
        std::fs::create_dir_all(root.join("mcp-settings")).unwrap();
        std::fs::write(
            root.join("mcp-settings/preferences.json"),
            serde_json::to_vec(&prefs).unwrap(),
        )
        .unwrap();
        std::fs::write(&release, "").unwrap();
        let result = task.await.unwrap();
        assert_eq!(
            ids.iter()
                .filter(|id| root.join(format!("entered-{id}")).exists())
                .count(),
            4
        );
        assert!(result.values().all(|o| !o.installed));
        drop(scope);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn total_inventory_budget_aborts_owned_trees_and_releases_all_read_owners() {
        let (root, _) = script("print('unused')");
        let runtime = crate::Runtime::new(&root);
        let mut selected = crate::catalog::Selection::default();
        selected.features.insert("module:content-creation".into());
        runtime.save(selected, 0).unwrap();
        let python = root.join("module-setup/.venv-modules/content-creation/bin/python");
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        let late = root.join("late-after-budget");
        let child = format!(
            "import time;from pathlib import Path;time.sleep(.6);Path({:?}).touch()",
            late
        );
        std::fs::write(&python,format!("#!/usr/bin/python3\nimport sys,subprocess,time\nsubprocess.Popen([sys.executable,'-c',{:?}])\ntime.sleep(20)\n",child)).unwrap();
        std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o700)).unwrap();
        let plan = runtime
            .plan(&runtime.selection().unwrap(), &Default::default())
            .unwrap();
        let scope = ObservationScope::new(&runtime, true, CancellationToken::new()).unwrap();
        let start = std::time::Instant::now();
        let result = observe_bounded(
            &root,
            &plan,
            CancellationToken::new(),
            &scope,
            Duration::from_millis(200),
        )
        .await;
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(!result["module:content-creation"].installed);
        drop(scope);
        runtime.save(runtime.selection().unwrap(), 1).unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!late.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, not(unix)))]
mod unsupported_platform_tests {
    #[tokio::test]
    async fn unsupported_containment_fails_before_even_resolving_an_executable() {
        assert!(matches!(
            super::probe_scoped(
                std::path::Path::new("not-an-executable-cc-mcp"),
                &[],
                None,
                &crate::CancellationToken::new(),
                None,
                ""
            )
            .await,
            super::Probe::Unsupported
        ));
    }
}
