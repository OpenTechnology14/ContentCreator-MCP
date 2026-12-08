# Release readiness

Apache-2.0 was selected; original MIT attribution and dependency licenses remain. Source disclosure, tested package acceptance and production acceptance are separate.

## Experimental source disclosure

- [x] Separate initialized repository and complete candidate-only history; no private ancestry.
- [x] Explicit public file hashes; headless/shared code, generic data, fixed helper and one optional workflow only.
- [x] Business/account/provider catalog replaced with synthetic contexts; separate local state/vault namespace.
- [x] Apache-2.0, original MIT notice and all locked dependency license declarations retained.
- [x] Source/history secret and host-data scans pass.
- [x] Independent source-disclosure review approved the exact initial code snapshot and complete reachable history.

After that review passes, the already-authorized experimental candidate branch may be public. This source-only disclosure does not assert that it compiles or grant runtime/production approval.

## Package/main/binary acceptance

- [x] Ubuntu Cargo build and workspace tests passed: 55 Rust tests, zero failures.
- [x] Actual SDK stdio initialization/list/tool-call and CLI persistence fixtures passed.
- [x] Initial build/test results reviewed before source main promotion. Package-registry/binary distribution remains separate and is not performed.

[Package CI](https://github.com/OpenTechnology14/ContentCreator-MCP/actions/runs/47973745985) established these results on the independently reviewed code snapshot: locked Rust workspace tests/build and five source-boundary tests passed. Source-disclosure review alone did not mark them passed. The macOS-gated OBS cancellation fixture did not run on Linux. No binary or package-registry release is made.

No live app/audience review, recording, model/provider call, GPU creative output or real-service acceptance is performed. Windows process-based dependency observations remain unsupported/manual. No production or native acceptance follows from public source.
