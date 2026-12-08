// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! A real official-SDK client launches the independently built stdio executable.
use rmcp::{model::CallToolRequestParams, transport::TokioChildProcess, ServiceExt};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
fn home() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "cc-mcp-protocol-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&p).unwrap();
    p
}
fn cli(home: &std::path::Path, args: &[&str], input: Option<&Value>) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_extend-headless"));
    cmd.args(args)
        .env("PATH", "")
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("LOCALAPPDATA", home.join("data"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    }
    drop(child.stdin.take());
    child.wait_with_output().unwrap()
}
#[tokio::test]
async fn real_stdio_initialize_list_structured_success_and_disabled_crafted_calls() {
    let home = home();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_extend-headless"));
    cmd.arg("mcp")
        .env("PATH", "")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("LOCALAPPDATA", home.join("data"));
    let transport = TokioChildProcess::new(cmd).unwrap();
    let client = ().serve(transport).await.unwrap(); // initialize + initialized over actual stdio
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 14);
    assert!(!tools
        .iter()
        .any(|t| t.name.contains("shell") || t.name.contains("install")));
    let result = client
        .call_tool(CallToolRequestParams::new("features"))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        result.structured_content.as_ref().unwrap()["schema_version"],
        1
    );
    let result = client
        .call_tool(
            CallToolRequestParams::new("create").with_arguments(
                json!({"profile":"content-main","workflow":"/tmp/raw.json","edits":[]})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert_eq!(
        result.structured_content.unwrap()["error"]["code"],
        "feature_disabled"
    );
    let invalid=client.call_tool(CallToolRequestParams::new("create").with_arguments(json!({"profile":"content-main","workflow":"arbitrary","edits":[],"shell":"secret"}).as_object().unwrap().clone())).await;
    assert!(invalid.is_err() || invalid.unwrap().is_error == Some(true));
    client.cancel().await.unwrap();
    fs::remove_dir_all(home).unwrap();
}
#[test]
fn cli_preset_and_save_survive_independent_restart_and_reject_stale_writes() {
    let home = home();
    let result = cli(&home, &["preset", "creator", "no-ui"], None);
    assert!(result.status.success());
    let selected: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(selected["desktop_ui"], false);
    let saved = cli(&home, &["save"], Some(&selected));
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let state: Value = serde_json::from_slice(&cli(&home, &["selection"], None).stdout).unwrap();
    assert_eq!(state["revision"], 1);
    assert_eq!(state["features"], selected["features"]);
    assert!(!cli(&home, &["save"], Some(&selected)).status.success());
    let plan = cli(&home, &["plan"], None);
    assert!(plan.status.success());
    let plan: Value = serde_json::from_slice(&plan.stdout).unwrap();
    let obs = plan["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "obs")
        .unwrap();
    assert!(obs["required_by"]
        .as_array()
        .unwrap()
        .contains(&json!("module:creator-experience")));
    assert!(!selected["features"]
        .as_array()
        .unwrap()
        .contains(&json!("obs-read")));
    let mut minimal = state;
    minimal["features"] = json!(["workflow-discovery"]);
    minimal["preset"] = json!("custom");
    assert!(cli(&home, &["save"], Some(&minimal)).status.success());
    let plan: Value = serde_json::from_slice(&cli(&home, &["plan"], None).stdout).unwrap();
    assert!(plan["dependencies"].as_array().unwrap().is_empty());
    fs::remove_dir_all(home).unwrap();
}
