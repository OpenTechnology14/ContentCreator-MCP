// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
use feature_runtime::comfyui::{self, TransportPolicy};
use recording_library::{RecordingLibrary, RecordingStatus};
use serde_json::json;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn configured_redirects_are_preserved_but_direct_local_never_follows() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/system_stats"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/actual_stats"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/actual_stats"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"devices":[]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/queue"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"queue_pending":[]})))
        .mount(&server)
        .await;
    assert!(
        comfyui::get_status_with_transport(&server.uri(), TransportPolicy::Configured)
            .await
            .unwrap()
            .connected
    );
    let before = server.received_requests().await.unwrap().len();
    assert!(
        !comfyui::get_status_with_transport(&server.uri(), TransportPolicy::DirectLocal)
            .await
            .unwrap()
            .connected
    );
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), before + 1);
    assert_eq!(requests.last().unwrap().url.path(), "/system_stats");
}
#[tokio::test]
async fn official_error_history_is_terminal_and_malformed_success_is_not_success() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/history/error")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"error":{"status":{"completed":false,"status_str":"error","messages":[["execution_error",{"exception_message":"private-marker"}]]},"outputs":{}}}))).mount(&server).await;
    let status = comfyui::get_prompt_status_with_transport(
        &server.uri(),
        "error",
        TransportPolicy::DirectLocal,
    )
    .await
    .unwrap();
    assert!(status.completed);
    assert!(!status.success);
    assert!(!json!(status).to_string().contains("private-marker"));
    Mock::given(method("GET"))
        .and(path("/history/bad"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"bad":{"status":{"completed":true},"outputs":{}}})),
        )
        .mount(&server)
        .await;
    assert!(comfyui::get_prompt_status_with_transport(
        &server.uri(),
        "bad",
        TransportPolicy::DirectLocal
    )
    .await
    .is_err());
}
#[test]
fn scoped_capacity_never_evicts_foreign_records_and_retains_legacy_eviction() {
    let root = std::env::temp_dir().join(format!("cc-mcp-r2-capacity-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let lib = RecordingLibrary::new(root.join("library")).unwrap();
    let mut foreign_id = String::new();
    for n in 0..500 {
        let p = root.join(format!("{n}.mp4"));
        std::fs::write(&p, b"synthetic").unwrap();
        let r = lib
            .register_scoped(
                p,
                if n == 0 {
                    "video-review"
                } else {
                    "content-main"
                },
            )
            .unwrap();
        if n == 0 {
            foreign_id = r.record.id.clone();
            lib.update_scoped(&r.record.id, RecordingStatus::Archived, "video-review")
                .unwrap();
        }
    }
    let p = root.join("new.mp4");
    std::fs::write(&p, b"new-synthetic").unwrap();
    assert!(lib.register_scoped(&p, "content-main").is_err());
    assert_eq!(lib.list().unwrap().len(), 500);
    assert!(lib
        .list()
        .unwrap()
        .iter()
        .any(|r| r.record.id == foreign_id));
    let own = lib
        .list()
        .unwrap()
        .into_iter()
        .find(|r| r.record.content_profile_id.as_deref() == Some("content-main"))
        .unwrap();
    lib.update_scoped(&own.record.id, RecordingStatus::Archived, "content-main")
        .unwrap();
    assert!(lib.register_scoped(&p, "content-main").is_ok());
    assert!(lib
        .list()
        .unwrap()
        .iter()
        .any(|r| r.record.id == foreign_id));
    assert!(!lib
        .list()
        .unwrap()
        .iter()
        .any(|r| r.record.id == own.record.id));
    assert!(root.join("0.mp4").is_file());
    let legacy = root.join("legacy.mp4");
    std::fs::write(&legacy, b"synthetic").unwrap();
    lib.register(
        &legacy,
        recording_library::RecordingOrigin::ManualImport,
        None,
        Some("content-main"),
    )
    .unwrap();
    assert!(!lib
        .list()
        .unwrap()
        .iter()
        .any(|r| r.record.id == foreign_id));
    assert!(root.join("0.mp4").is_file());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn loopback_identity_is_dns_independent_conservative_and_port_scoped() {
    use feature_runtime::local_service_identity as identity;
    let expected = identity("http://127.0.0.1").unwrap();
    for url in [
        "HTTP://LOCALHOST:80/",
        "http://localhost./",
        "http://127.1:80/",
        "http://[::1]:80/",
        "http://127.0.0.2:80",
    ] {
        assert_eq!(identity(url).unwrap(), expected, "{url}");
    }
    assert_ne!(
        identity("http://127.0.0.1:8188").unwrap(),
        identity("http://localhost:8189").unwrap()
    );
    for url in [
        "https://localhost:80",
        "http://remote.invalid:80",
        "http://localhost:80/a",
        "http://user:pass@localhost:80",
        "http://localhost:80?secret=x",
    ] {
        assert!(identity(url).is_err());
    }
}
