// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
//! Shared existing desktop workspace-kind contract, usable without Tauri.
pub fn kind_allows(profile_kind: &str, workspace: &str) -> bool {
    matches!(workspace, "content" | "stream")
        && (profile_kind == workspace || profile_kind == "hybrid")
}
