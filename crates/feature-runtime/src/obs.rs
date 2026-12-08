// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! Shared OBS connection and read-only observation.
use command_error::ErrorEnvelope;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
/// Lazily-established, shared OBS connection. `obws::Client` is Send+Sync
/// but not `Clone`, so this cache — not the client itself — is what gets
/// `Arc`'d around to the Tauri commands and (later) `StreamRelayManager`.
pub struct ObsClientCache(AsyncMutex<Option<obws::Client>>);

impl ObsClientCache {
    pub fn new() -> Self {
        Self(AsyncMutex::new(None))
    }

    /// Drops the cached connection — called by `set_config` when
    /// host/port/password actually change, so the next request reconnects
    /// with the new credentials instead of reusing a stale client.
    pub async fn clear(&self) {
        *self.0.lock().await = None;
    }
}

impl Default for ObsClientCache {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObsStatus {
    pub connected: bool,
    pub obs_version: Option<String>,
    pub ws_version: Option<String>,
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneInfo {
    pub name: String,
    pub index: usize,
    pub is_current: bool,
}

pub async fn connect(
    host: &str,
    port: u16,
    password: Option<&str>,
) -> Result<obws::Client, ErrorEnvelope> {
    tokio::time::timeout(CONNECT_TIMEOUT, obws::Client::connect(host, port, password))
        .await
        .map_err(|_| ErrorEnvelope::timeout(format!("connecting to OBS at {host}:{port}")))?
        .map_err(|e| map_obs_err(e, "connecting to OBS"))
}

pub fn map_obs_err(e: obws::error::Error, context: &str) -> ErrorEnvelope {
    match e {
        obws::error::Error::Connect(_) => {
            ErrorEnvelope::dependency_unreachable(format!("{context}: {e}"))
        }
        obws::error::Error::Timeout => ErrorEnvelope::timeout(format!("{context}: {e}")),
        obws::error::Error::Handshake(_) => ErrorEnvelope::invalid_request(format!(
            "{context}: {e} (check the OBS WebSocket password)"
        )),
        obws::error::Error::Api { code, message } => ErrorEnvelope::invalid_request(format!(
            "{context}: OBS rejected the request (code {code:?}): {message:?}"
        )),
        _ => ErrorEnvelope::dependency_unreachable(format!("{context}: {e}")),
    }
}

/// Ensures `cache` holds a live client, connecting if it doesn't. Does not
/// retry a request failure on its own — `with_client` below owns the
/// drop-and-retry-once behavior for an already-connected-but-now-stale
/// client.
async fn get_or_connect<'a>(
    cache: &'a ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
    check: &(dyn Fn() -> bool + Send + Sync),
) -> Result<tokio::sync::MutexGuard<'a, Option<obws::Client>>, ErrorEnvelope> {
    if !check() {
        return Err(ErrorEnvelope::invalid_request("Observation revoked"));
    }
    let mut guard = cache.0.lock().await;
    if !check() {
        return Err(ErrorEnvelope::invalid_request("Observation revoked"));
    }
    if guard.is_none() {
        *guard = Some(connect(host, port, password).await?);
    }
    Ok(guard)
}

/// Runs `f` against a live client, retrying once (dropping the stale client
/// and reconnecting) if the first attempt fails with anything other than
/// our own request timeout. This is the load-bearing piece that turns a
/// dropped mid-session connection into a self-healing next call instead of
/// a permanent failure.
pub async fn with_client<T, F>(
    cache: &ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
    f: F,
) -> Result<T, ErrorEnvelope>
where
    F: for<'c> Fn(
        &'c obws::Client,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<T, obws::error::Error>> + Send + 'c>,
    >,
{
    with_client_checked(cache, host, port, password, f, &|| true).await
}
pub async fn with_client_checked<T, F>(
    cache: &ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
    f: F,
    check: &(dyn Fn() -> bool + Send + Sync),
) -> Result<T, ErrorEnvelope>
where
    F: for<'c> Fn(
        &'c obws::Client,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<T, obws::error::Error>> + Send + 'c>,
    >,
{
    {
        let guard = get_or_connect(cache, host, port, password, check).await?;
        let client = guard.as_ref().expect("just connected");
        if !check() {
            return Err(ErrorEnvelope::invalid_request("Observation revoked"));
        }
        match tokio::time::timeout(REQUEST_TIMEOUT, f(client)).await {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(_)) => {} // fall through to drop + retry below
            Err(_) => return Err(ErrorEnvelope::timeout("waiting for OBS to respond")),
        }
    }

    // The cached client errored on a real request (not our timeout) — treat
    // it as stale, drop it, and retry once against a fresh connection.
    if !check() {
        return Err(ErrorEnvelope::invalid_request("Observation revoked"));
    }
    cache.clear().await;
    let guard = get_or_connect(cache, host, port, password, check).await?;
    let client = guard.as_ref().expect("just connected");
    if !check() {
        return Err(ErrorEnvelope::invalid_request("Observation revoked"));
    }
    tokio::time::timeout(REQUEST_TIMEOUT, f(client))
        .await
        .map_err(|_| ErrorEnvelope::timeout("waiting for OBS to respond"))?
        .map_err(|e| map_obs_err(e, "sending request to OBS"))
}

/// Get OBS connection status. Polled every ~2s by the frontend — must never
/// surface an error UI on the routine "OBS isn't open yet," so every
/// failure degrades to `connected: false` instead of propagating.
pub async fn get_status(
    cache: &ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
) -> ObsStatus {
    get_status_checked(cache, host, port, password, &|| true).await
}
pub async fn get_status_checked(
    cache: &ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
    check: &(dyn Fn() -> bool + Send + Sync),
) -> ObsStatus {
    let result = with_client_checked(
        cache,
        host,
        port,
        password,
        |client| Box::pin(async move { client.general().version().await }),
        check,
    )
    .await;

    match result {
        Ok(version) => ObsStatus {
            connected: true,
            obs_version: Some(version.obs_studio_version.to_string()),
            ws_version: Some(version.obs_web_socket_version.to_string()),
            platform: Some(version.platform),
        },
        Err(_) => ObsStatus {
            connected: false,
            obs_version: None,
            ws_version: None,
            platform: None,
        },
    }
}

pub fn to_scene_infos(scenes: obws::responses::scenes::Scenes) -> Vec<SceneInfo> {
    let current_name = scenes
        .current_program_scene
        .as_ref()
        .map(|s| s.name.clone());
    scenes
        .scenes
        .into_iter()
        .map(|s| {
            let is_current = current_name.as_deref() == Some(s.id.name.as_str());
            SceneInfo {
                name: s.id.name,
                index: s.index,
                is_current,
            }
        })
        .collect()
}

pub async fn get_scenes(
    cache: &ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
) -> Result<Vec<SceneInfo>, ErrorEnvelope> {
    get_scenes_checked(cache, host, port, password, &|| true).await
}
pub async fn get_scenes_checked(
    cache: &ObsClientCache,
    host: &str,
    port: u16,
    password: Option<&str>,
    check: &(dyn Fn() -> bool + Send + Sync),
) -> Result<Vec<SceneInfo>, ErrorEnvelope> {
    let scenes = with_client_checked(
        cache,
        host,
        port,
        password,
        |client| Box::pin(async move { client.scenes().list().await }),
        check,
    )
    .await?;
    Ok(to_scene_infos(scenes))
}
