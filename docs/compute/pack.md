# Local Git package creation

`compute::pack::prepare` creates an offline Git pack for one exact, already-present committed SHA. It does not send the pack, update refs, stage files, or read the worktree as package input. The destination and transfer authorization remain the caller's responsibility.

The first package includes the commit's full reachable history. An incremental package is allowed only when the supplied full base SHA is present locally and is an ancestor of the exact tip. Both requests fail closed if the outgoing commit history cannot pass the existing push-safety inspection, is shallow or exceeds its commit bound, contains sensitive paths/content, contains a Git LFS pointer, or cannot be inspected. Git submodules are rejected by that same history inspection. No remote, credential, hook, replacement ref, lazy object fetch, submodule, or LFS expansion is used.

Git is invoked without a shell through a fixed local operation. The pack is generated from the requested commit and optional negative base only, with deterministic single-threaded settings and no thin-pack dependency. The capture is binary-safe, time-bounded, and limited to 100 MiB; malformed, empty, incomplete, or oversized output is rejected. Its SHA-256 is computed over the exact returned bytes. A failed or interrupted capture returns no partial package. If required objects are not already local, callers must provision them through a separately authorized mechanism before packaging.

Tests use temporary local repositories and assert identical bytes for repeated packaging, full-history versus ancestor-excluding commit counts, refusal of unsafe history, and unchanged checkout state. They are authored here but are not run on the user's development PC under the repository's local-work policy; remote validation remains pending.

The [separate transfer command](equipos.md#enviar-código-sin-publicar-ramas) regenerates this package after consent and checks its digest, length and commit count before contacting a pinned account. The node must opt into [isolated imports](incoming.md); no build or agent starts as a consequence of receipt.
