# First-turn background context

AETHER reads a per-instance background discovery snapshot once per turn and reuses the resulting world across provider steps. Current in-memory events are still included when the turn starts. Terminal discovery and Pi transcript enumeration no longer run on the provider-turn path; explicit tools remain on demand and retain their existing guards.

## Freshness and limits

- The worker refreshes roughly every two seconds. Host and session-link sections report their observation time and are marked fresh, stale, warming or unavailable. Missing data is not evidence that no agent exists; stale data is not live.
- Host entries are capped at 64 terminals and 64 programs, with bounded fields and console runs. Session links are capped at 512; selected-session families are capped at 32 identifiers. These limits make the view incomplete, not an inventory.
- A failed refresh preserves the last successful data, marks it stale and reports the failure. No cache lock is held while calling the host or scanning transcripts.
- Each AETHER instance owns its worker. Destruction signals it, wakes it and joins it; an in-flight host or filesystem call must return before the join completes. No detached poller or global cache is used.

## First-request agent evidence

The first provider request includes bounded in-memory event evidence and an `agent_tree` projection. A selected session limits the projection to its observed family. Without one, an exact project-name token narrows the view only when it uniquely matches an observed project; ambiguous or unmatched names leave a bounded recent window. The latest captured prompt, tool or permission event, recent messages/errors and observed child identities/missions are untrusted data. `latestStateEvidence` is timestamped and takes precedence over the tree's older interpretation; an end marker does not invent a successful result.

The existing owned worker also refreshes at most 100 newest derived digest rows globally; the request uses at most 12 relevant rows and reports the cache observation time, freshness and the fact that the window may omit evidence. Rows are matched to an observed session and source; if a session identifier is observed under multiple sources, its tree and derived history are withheld rather than merged. Gentle Shell is matched to Pi, not its model provider. Digest command, error and modified-file fields are historical observations, not live state. A tool start is an attempted operation, not proof that a file was created, modified or read. The current digest format records modified paths but does not reliably distinguish reads from creations; unavailable capture and unlinked subagent missions stay unknown. Fields depend on what each Claude, Codex, Pi, OpenCode or AGY source actually captured; no source is assumed to provide every field. Existing redaction applies, capture is not enabled by this view, and the whole projection remains inside the untrusted world fence.

## Background project Git

A separate owned worker observes up to 16 known roots or observed projects. A uniquely named project can use its cached branch, abbreviated commit and possible changes in the first request (one folder that arrives spelled two ways, by letter case, slash style or a trailing slash, counts as one project, the saved root's spelling first); the request does not invoke Git or validate the filesystem. Observations carry their time and become stale after ten seconds. Cold, unavailable and ambiguous results do not mean clean or idle. A slow Git read does not hold the host snapshot lock; shutdown waits for the in-flight bounded command.

Each observation checks the existing project guard before and after the read and uses private temporary Git metadata and an index copy. Git startup uses an empty owned home, disabled implicit system configuration and attributes, and cleared inherited redirects. Fixed `git config --file - --no-includes` queries receive an already-open, validated local or global config handle as stdin, not a reopened path or a copied config body. Reads are serialized and rewound, and file identity and revision are rechecked; a replacement or change makes the observation unavailable. Windows permits atomic replacement while retaining the original handle. Explicit `git config --system --no-includes` queries obtain only allowlisted system scalars or key presence without enabling implicit system loading. Query output and duration are bounded. Source includes, filters, hooks and remotes are never installed in the isolated configuration. Default global and system attribute/ignore locations are checked for presence only, not read; runtime uses a separate path-only query for the system attributes location. Tests use no global/system source unless supplied an explicit task-owned fixture. Lazy fetching is disabled. The logical repository's object database remains read-only backing storage, not a per-object filesystem sandbox. Loose and bounded packed branch references are supported; linked worktrees, missing indexes and other unsupported layouts are unavailable. Temporary metadata is removed after use.

`core.autocrlf`, `core.eol` and `core.filemode` use local-over-global-over-system precedence and validated Git defaults when those scopes are known. Config includes, inaccessible scopes, external attributes and Git info attributes make affected tracked status unknown; filtered paths are omitted rather than treated as proven changes. Active info excludes or external excludes make untracked coverage unknown, so unprovable untracked paths are omitted. Attribute checks enumerate the complete tracked index even when status is empty, plus reported tracked paths such as staged deletions. They use NUL-delimited paths, not quoted display text. A custom filter makes coverage unknown even with no reported changes; enumeration or attribute-query failures, including the existing 64 KiB output cap, make the observation unavailable rather than precise. Submodule status is excluded with `--ignore-submodules=all`; nested repositories are not inspected. Specific coverage reasons accompany limited results. The abbreviated commit preserves existing credential redaction. All Git output remains untrusted and redacted.

The worker remembers at most 16 root identities and refuses additional unseen roots once that history is full, rather than forgetting a revocation. A successful production observation can run up to 30 bounded Git commands per project; projects are refreshed serially, so the two-second pause is not a per-project freshness guarantee. Each command has a ten-second timeout. On Windows the worker holds existing project path components against replacement while reading; other platforms use the existing canonical-path and authorization revalidation without an atomic rename lock. A filesystem change after an observation is not synchronously detected by a query. Destruction joins the worker and may wait for its bounded in-flight Git commands.

## Response guidance

The first provider request asks for an approachable, empathetic answer without empty introductions: explain observed failures, loops or risks with their likely impact and a concrete next step, marking inferences as such. Short prose carries the explanation; bullets carry technical facts rather than raw logs.

For status questions already answered by sufficiently fresh supplied observations, the guidance requests a final answer without redundant tool discovery. Stale, partial, warming or missing data remains uncertain. Material gaps, conflicting evidence and explicit requests to refresh or inspect details may still use the existing tools; only missing information needs fetching. Actions retain their tools, confirmations, safety rules and budgets. Pi session-tail guidance follows the same evidence-gap condition.

Public provider-boundary tests verify delivery of these instructions with real synthetic event evidence and unchanged action/settings/audit state. Canned provider replies do not establish live-model tone or tool choices; no live-model evaluation is performed by these tests.

## Deterministic acceptance

Run from the repository root with the existing Rust/Node toolchains and cached dependencies. On Windows, use an MSVC developer environment; select a separate `CARGO_TARGET_DIR` if the running desktop app locks the normal target.

```sh
cargo test --locked --offline --manifest-path src-tauri/Cargo.toml --lib
cargo test --locked --offline --manifest-path src-tauri/Cargo.toml --test native_activity native_watchers_share_store_and_public_ui_events -- --exact
npm test
```

The second command generates synthetic `.tmp/native-activity/events.json` through the native watchers; the frontend suite consumes it. The library-only suite does not generate this integration fixture. No hand-written event substitute or separate fixture generator is needed. Live-service tests remain opt-in/ignored.

Run full acceptance from an isolated source copy with its own build target: some fixtures create source-local `target/` children independently of `CARGO_TARGET_DIR`. Use a temporary directory outside any Git checkout for the full suite: tests for non-repositories must not inherit an ancestor `.git`. Synthetic Windows profiles must keep `APPDATA` aligned with `USERPROFILE/AppData/Roaming` rather than removing that variable to skip checks.

The blocked-host regression proves that the provider can receive its first request before discovery is released, not a wall-clock guarantee for model/network latency. Program-inventory fixtures explicitly await actual cache publication during test setup before their first query; cold/blocked-host tests separately retain the nonblocking, unknown-data contract. A supplied catalog whose entries are all unavailable reports `(none available)`; no supplied catalog still reports unknown data. Cached facts keep their existing freshness labels.

Windows acceptance in a fresh source copy and build target passed: **3041 Rust library tests** (14 ignored), the native watcher fixture producer (**1 passed**), and **731 frontend tests** (12 Columns tests skipped). The native fixture's public Thread/privacy/source-isolation consumer passed. The focused prompt-equality and source build-ID checks also passed. Source-tree digests matched before/after execution in both the original and prepared copies; the full run took about 5m38s including preparation and compilation. These timings are verification costs, not first-response latency measurements. First-request fixtures verify captured evidence, uncertainty and preserved action boundaries; prompt-contract tests do not measure live-model conversational quality.

## Scope

This removes discovery waits from context assembly; it does not promise zero model or network latency. Existing confirmation, egress and root controls still apply to actions and explicit tools.
