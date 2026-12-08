# Release readiness

Apache-2.0 was selected; original MIT attribution and dependency licenses remain. Source disclosure, tested package acceptance and production acceptance are separate.

## Experimental source disclosure

- [x] Separate initialized repository and complete candidate-only history; no private ancestry.
- [x] Explicit public file hashes; headless/shared code, generic data, fixed helper and one optional workflow only.
- [x] Business/account/provider catalog replaced with synthetic contexts; separate local state/vault namespace.
- [x] Apache-2.0, original MIT notice and all locked dependency license declarations retained.
- [x] Source/history secret and host-data scans pass.
- [ ] Final independent source-disclosure review of the exact corrected candidate.

After that review passes, the already-authorized experimental candidate branch may be public. This source-only disclosure does not assert that it compiles or grant runtime/production approval.

## Package/main/binary acceptance

- [ ] Cargo build and workspace tests on this exact candidate.
- [ ] Actual SDK stdio fixture execution on this exact candidate.
- [ ] Review final build/test results before main promotion, package registry or binary release.

Build and actual protocol execution are not yet verified on this candidate. Source disclosure approval does not mark those checks passed. Package CI must establish the real results before main promotion or package/binary distribution.

No live app/audience review, recording, model/provider call, GPU creative output or real-service acceptance is performed. Windows process-based dependency observations remain unsupported/manual. No production or native acceptance follows from public source.
