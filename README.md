# ContentCreator-MCP

Standalone local MCP server and CLI for selected creator workflows. Apache-2.0; original MIT notices and third-party notices are retained. This repository contains no desktop GUI, cloud service, model weights or account data.

## Verified source checkpoint

[Ubuntu package CI](https://github.com/OpenTechnology14/ContentCreator-MCP/actions/runs/47973745985) passed the standalone build, 55 Rust tests (including real SDK stdio initialization/tool calls and independent CLI persistence), and five source-release scanner tests. The initial code snapshot received independent source-disclosure/privacy/license/history approval. This is source publication, not binary/package-registry distribution or production/live-service acceptance. The OBS cancellation fixture gated to macOS was not executed by the Linux job.

## What is implemented

The real MCP transport is local **stdio**, using the Rust MCP SDK. The executable is named `extend-headless` for compatibility. Its 14 tools are `features`, `selection`, `plan`, `readiness`, `profiles`, `workflows`, `workflow_inputs`, `obs_status`, `obs_scenes`, `recordings`, `create`, `jobs`, `job_status`, and `abandon_job`.

OBS tools inspect status/scenes only. ComfyUI creation runs a bundled, validated image-upscaling graph with bounded literal edits against an existing loopback ComfyUI. Required models and UltimateSDUpscale nodes must already be installed with appropriate terms. Job results are profile-scoped; abandoning observation does not cancel GPU work. Recording discovery lists metadata already registered in this package’s local ledger; it does not import the desktop app’s library or record video.

Feature/module catalog entries also describe optional external setup prerequisites. Those entries are planning metadata, not implementations of Blender, Krita, sports analytics, publishing or the other applications. Full/Creator/Stream are selection presets. The desktop/no-ui preference is retained data; this package ships no GUI. Nothing is installed or started automatically. Windows process-backed dependency observations remain unsupported/manual; this is not Windows native acceptance.

## Build and test

Install stable Rust and Cargo, then run:

```sh
cargo build --locked -p extend-headless
cargo test --locked --workspace
python3 scripts/verify_release.py
```

Tests use synthetic local fixtures and mock loopback servers, not real accounts, OBS, models or GPU jobs. A successful build does not certify external apps or creative output.

## First run and local selection

```sh
cargo run --locked -p extend-headless -- catalog
cargo run --locked -p extend-headless -- preset creator no-ui > selection.json
cargo run --locked -p extend-headless -- save < selection.json
cargo run --locked -p extend-headless -- readiness
```

Selection is disabled by default and must be enabled locally. `save` checks the current revision, so obtain a fresh preset/selection before updating. MCP cannot enable its own features or install dependencies. Selecting only workflow discovery requires no OBS, Docker or ComfyUI.

The separate OS-local data root is `ContentCreatorMCP`; it never automatically reads the desktop app’s existing state. Generic built-in profiles are sample contexts, not social accounts or audience personas. The private settings namespace is `mcp-settings`; default endpoints are local OBS on port 4455 and ComfyUI on port 8188. Local operators can edit the public connection settings using the exact Preferences schema documented in `docs/CONTRACT.md`; passwords must remain in the OS credential manager. A missing credential entry attempts an unauthenticated OBS connection; an OBS server requiring authentication will reject it. A locked/unavailable credential store produces an unavailable error. No credential write tool is exposed by MCP.

## MCP client registration

Build first, then use your client’s standard local-server configuration:

```json
{"mcpServers":{"contentcreator":{"command":"/path/to/ContentCreator-MCP/target/debug/extend-headless","args":["mcp"]}}}
```

Replace the executable path with your own built artifact. Stdout is protocol-only in `mcp` mode. There is no HTTP listener, remote authentication/OAuth, hosted endpoint, shell tool, raw-workflow executor, broadcast/publishing tool or installer in this package.

## Agent workflows

Ideas, bugs, decisions and proposals for this repository can follow the open-source [Agent Workflows](https://github.com/OpenTechnology14/AgentWorkflows) library: instruction packages for an agent skill, a Codex plugin and plain chat tools. The library has no server today; an MCP server for it is planned but not built, and nothing here calls it. This server keeps its local-first, stdio-only contract regardless.

## Boundaries and release status

See [the contract](docs/CONTRACT.md), [release checklist](docs/RELEASE_READINESS.md), and [third-party notices](THIRD_PARTY_NOTICES.md). Experimental source may be public after source-disclosure review; Rust build/test and protocol evidence remain separate acceptance gates before main/package/binary release. This source candidate is not a production acceptance claim. Local fixture evidence, actual external-service acceptance and release verification are distinct. Report suspected security issues privately to the repository maintainers rather than posting credentials or private media.
