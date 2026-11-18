# Terminal/session reliability — implementation decisions

- S2: startup readiness requires visible output plus host-observed output idle, not
  elapsed spawn time. Observation backs off from 20 to 500 ms within the existing
  deadline. Trust/permission questions, ExpectedOwner and Gentle profile ACK stay
  authoritative. No retry follows an ambiguous write or a failed Enter; only a
  pre-write profile rejection can keep waiting, plus one narrowly guarded native
  owner-to-feed link recovery (see Key Learnings). PTY success is not agent acceptance.
- S3: native unseeded launches reuse the existing one-to-one session linker, with
  an exact host-advertised owner, a newly observed session start and positive cwd
  match. Ambiguous candidates remain separate and cannot authorize writes. The
  host serializes link updates, refuses an identity already owned elsewhere and
  rejects stale ExpectedOwner values after linking. Claude/Gentle seeded IDs retain
  their exact links. Radar fills missing telemetry project from that exact host.
- S3: the event store retains bounded per-session project identity across ring
  eviction and missing/blank cwd. A later explicit project can update it; clear
  resets identity. This is independent of the ten-minute live window.
- S3: external worktree display associations use reciprocal `.git` → `gitdir` →
  `commondir`/`gitdir` metadata, with bounded 4 KiB reads and a 64-entry, five-second
  positive/negative cache. The parent is canonical; worktree path and branch remain
  metadata. A subdirectory lookup walks at most 32 ancestors, stopping at the first
  `.git` marker, including ordinary repositories and malformed pointers. No subprocess,
  recursive scan or authorization grant is involved.
- S3: TUI `HostObservation` now uses the same `session_links(list, events)` and host
  `link` operation as desktop. Its existing worker performs the calls off the UI
  thread; no second poller was added. Successful links trigger one immediate list
  refresh, so callers do not derive ExpectedOwner from the invalidated snapshot.

## Known metadata layout limits

External display resolution supports standard non-bare Git layouts with common
metadata at `<project>/.git` and reciprocal worktree administrative pointers under
`.git/worktrees/<id>`. Bare repositories, separate Git directories (`--separate-git-dir`),
and other nonstandard common-directory layouts remain unsupported: these files do
not unambiguously identify the parent working directory without additional configuration.
The resolver does not execute or interpret arbitrary Git config to guess that directory.
UNC/remote paths, symlink pointer files, oversized pointers and broken backlinks are
not accepted. The five-second negative cache may briefly delay recognition.

Runtime proof remains required on actual Claude, Codex and Gentle installations:
fast/slow startup, trust prompt, multiline task, attach/reopen and missing-cwd hooks
past ten minutes. Deterministic tests cannot prove third-party TUI acceptance.

## Key Learnings

- S2/S3 shared-link race: synchronous linking invalidates the list's native owner.
  The stateful fake now updates linked identity/agents and checks that the returned
  owner is accepted against actual host state, rather than merely logging `link`.
- Host `find` and owner `not_found` happen before the writer is touched. Only that
  rejection of the first text write permits one observation retry, within the
  existing backoff/deadline. Recovery requires the exact native host launch
  (id/program/cwd/start time), now linked with no substituted run; the recovered
  owner is pinned. Failed rejection and recovered attempt have separate truthful
  audit rows. Transport/IO errors and any failed Enter never authorize replay.
- Focused self-tests do not replace independent execution: the independent verifier
  ran zero tests; no verifier setup or denied probe was retried by this correction.
