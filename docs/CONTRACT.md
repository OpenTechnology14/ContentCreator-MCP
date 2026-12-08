# Local contract

MCP results use structured content with schema_version 1 and typed `result` or `error` plus the MCP error marker. Feature checks, profile admission, selection revision/locking and bounded cancellation remain enforced on crafted calls. Creation accepts a bundled workflow ID and validated literal edits, never a raw graph or caller executable. Loopback creation bypasses proxies/redirects and does not silently replay ambiguous submissions. Readiness is dependency evidence, not operational/creative acceptance.

## Local data and credentials

The OS-local `ContentCreatorMCP` directory contains feature-setup selection/jobs, mcp-settings public preferences, recording-library metadata and selected environment observations. No personal records are bundled. Use a separate temporary HOME/data directory for tests. Existing desktop data/vault namespaces are not migrated.

Public Preferences JSON has schema_version=1, enabled_packs=["stream","content"], active_page="home", layout="guided", obs_host="localhost", obs_port=4455, comfyui_url="http://localhost:8188". The settings reader uses `mcp-settings/preferences.json` under the package data root and its atomic settings file contract; inspect source before manual edits. It rejects unknown fields and secret-bearing URLs. OBS credential service uses namespace `ContentCreatorMCP`, application `org.contentcreator.mcp`, key `obs-password`. Never add that password to settings, client arguments or logs.

`recordings` exposes identities/availability/bytes/status for one valid sample Content context, not file paths or media. Sample IDs are content-main, stream-main, sample-hybrid and video-review. These are examples, not connected providers.

## Retry and recovery

Reload selection after revision conflicts. Missing dependencies/unsupported platforms stay unavailable/manual. Job observation never adopts another profile's record. An uncertain POST is not retried automatically. Local `reconcile-unknown PROFILE JOB ACKNOWLEDGEMENT` retains provenance and requires deliberate operator acknowledgement; MCP cannot invoke it. No global GPU interrupt is sent.
