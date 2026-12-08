// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! Official SDK cancellation + real loopback OBS protocol; credential operations use an
//! in-memory keyring store, never owner entries. Mac-specific initialization, not Windows proof.
#![cfg(target_os = "macos")]
use extend_headless::ExtendServer;
use feature_runtime::{catalog::Selection, Runtime};
use futures_util::{SinkExt, StreamExt};
use rmcp::{
    model::{CallToolRequestParams, ClientRequest},
    service::PeerRequestOptions,
    ServiceExt,
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Notify};
use tokio_websockets::{Message, ServerBuilder};

#[tokio::test]
async fn sdk_cancelled_obs_status_and_scenes_release_read_owner_and_auth_errors_are_sanitized() {
    // Initializes a store handle only; no lookup occurs until AFTER replacing it with mock.
    assert!(keyring::v1::Entry::store_status().is_ok());
    keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
    let root = std::env::temp_dir().join(format!(
        "cc-mcp-sdk-obs-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let runtime = Runtime::new(&root);
    let mut selection = Selection::default();
    selection.features.insert("obs-read".into());
    runtime.save(selection, 0).unwrap();
    for name in ["obs_status", "obs_scenes"] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut prefs = feature_runtime::preferences::Preferences::initial();
        prefs.obs_port = port;
        std::fs::create_dir_all(root.join("mcp-settings")).unwrap();
        std::fs::write(
            root.join("mcp-settings/preferences.json"),
            serde_json::to_vec(&prefs).unwrap(),
        )
        .unwrap();
        let entered = Arc::new(Notify::new());
        let signal = entered.clone();
        let listener_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (_, mut ws) = ServerBuilder::new().accept(stream).await.unwrap();
            ws.send(Message::text(
                json!({"op":0,"d":{"obsWebSocketVersion":"5.5.5","rpcVersion":1}}).to_string(),
            ))
            .await
            .unwrap();
            let _ = ws.next().await;
            ws.send(Message::text(
                json!({"op":2,"d":{"negotiatedRpcVersion":1}}).to_string(),
            ))
            .await
            .unwrap();
            let request: Value =
                serde_json::from_str(ws.next().await.unwrap().unwrap().as_text().unwrap()).unwrap();
            assert_eq!(request["d"]["requestType"], "GetVersion");
            signal.notify_one();
            // No response until cancellation. The socket belongs to this fixture only.
            tokio::time::sleep(Duration::from_secs(10)).await;
        });
        let (server_io, client_io) = tokio::io::duplex(32768);
        let handler = ExtendServer::new(runtime.clone());
        let server = tokio::spawn(async move {
            handler
                .serve(server_io)
                .await
                .unwrap()
                .waiting()
                .await
                .unwrap()
        });
        let client = ().serve(client_io).await.unwrap();
        let request: ClientRequest = serde_json::from_value(
            json!({"method":"tools/call","params":{"name":name,"arguments":{}}}),
        )
        .unwrap();
        let handle = client
            .send_cancellable_request(request, PeerRequestOptions::no_options())
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), entered.notified())
            .await
            .unwrap();
        handle
            .cancel(Some("synthetic OBS cancellation".into()))
            .await
            .unwrap();
        let start = std::time::Instant::now();
        loop {
            if runtime.observation_write_owner().is_ok() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(1));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            client
                .call_tool(CallToolRequestParams::new("features"))
                .await
                .unwrap()
                .is_error,
            Some(false)
        );
        client.cancel().await.unwrap();
        server.await.unwrap();
        listener_task.abort();
        let _ = listener_task.await;
    }
    // Authentication rejection is exercised below the real SDK with synthetic mock credentials.
    keyring::v1::Entry::new("ContentCreatorMCP", "org.contentcreator.mcp.obs-password")
        .unwrap()
        .set_password("synthetic-secret-marker")
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut prefs = feature_runtime::preferences::Preferences::initial();
    prefs.obs_port = port;
    std::fs::write(
        root.join("mcp-settings/preferences.json"),
        serde_json::to_vec(&prefs).unwrap(),
    )
    .unwrap();
    let fake = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (_, mut ws) = ServerBuilder::new().accept(stream).await.unwrap();
        ws.send(Message::text(json!({"op":0,"d":{"obsWebSocketVersion":"5.5.5","rpcVersion":1,"authentication":{"challenge":"Y2hhbGxlbmdl","salt":"c2FsdA=="}}}).to_string())).await.unwrap();
        let _ = ws.next().await;
        let _ = ws.send(Message::close(None, "synthetic rejection")).await;
    });
    let (server_io, client_io) = tokio::io::duplex(32768);
    let handler = ExtendServer::new(runtime.clone());
    let server = tokio::spawn(async move {
        handler
            .serve(server_io)
            .await
            .unwrap()
            .waiting()
            .await
            .unwrap()
    });
    let client = ().serve(client_io).await.unwrap();
    let result = client
        .call_tool(CallToolRequestParams::new("obs_status"))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(!serde_json::to_string(&result)
        .unwrap()
        .contains("synthetic-secret-marker"));
    client.cancel().await.unwrap();
    server.await.unwrap();
    fake.await.unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
