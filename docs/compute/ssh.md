# Compute SSH transport

The local adapter accepts a registry-selected `Machine` and one JSON request for `aether-node` protocol v1. It runs one fixed OpenSSH command and expects one JSON response containing the same unsigned `rid`, `ok`, and either `result` or `error`. Requests and responses are limited to 1 MiB. A timeout, malformed response, or transport failure is reported as an unknown remote outcome; callers must never retry it automatically.

## Manual host-key pin

Pairing requires a manually verified `ssh-ed25519` public **host** key, not a user key. Verify the VM host key through a trusted out-of-band channel before supplying it. The adapter computes the OpenSSH SHA-256 fingerprint and writes only that public key into a private, per-machine pin file below the trusted Compute data root. OpenSSH runs with `StrictHostKeyChecking=yes`, a fixed `HostKeyAlias`, and no global known-hosts file. A mismatch is returned as `host_key_rejected` so the parent can block the machine and require an explicit pin-change decision.

## Restricted user identity

Use a dedicated non-root Linux account and a dedicated SSH key authorized only for the intended VM. Store the private key locally with restrictive owner-only permissions and pass its absolute path as `identity_file_ref`. The registry and adapter store only that path reference; neither reads the identity nor searches ambient agent keys. `root`, leading-dash endpoints, and identity paths with wildcard syntax are rejected.

The adapter disables SSH configuration files, agents, forwarding, multiplexing, password and keyboard-interactive authentication, proxies, local commands, and interactive prompts. It sends only the fixed remote command `/usr/local/bin/aether-node serve`; user data is sent on stdin as bounded JSON, never interpolated into a shell command. Stderr is not returned raw. No connection is attempted during registry initialization or pairing; the parent must perform its authorization and confirmation flow before calling the adapter.

Every operation uses the [forced command](gate.md) and a single bounded envelope. An explicit pairing creates a local, non-credential controller marker outside the database. Its endpoint-specific tag is frozen in new approvals and travels alongside (not inside) the signed-off operation. A mismatched controller may be refused before a first start; refusal of a status or cancellation request cannot prove a previous job stopped. Never fall back to a raw SSH command, even with an older node.

This describes local behavior only. No VM, account, key, cloud API, network session, or SSH command was accessed to prepare this documentation.

## Operation/state gate

The SSH adapter rechecks the selected registry state against the requested operation. `pairing` permits only `hello` and `probe`, so a newly added machine can complete its bootstrap probe. `active` permits all protocol v1 operations. `paused` permits `hello`, `probe`, status and cancellation; results and [storage metadata](storage.md) are limited to the bound attempt. It also permits observing and suspending an existing agent and receiving its results/checkpoint. Neither role may start or preflight another job while paused. `blocked`, `removing`, and `removed` reject transport; a blocked entry requires the parent's explicit pin-change flow before it can probe again.

Use `preflight` (build) or `agent_preflight` (agents) only on an explicit request for that active host and role. Both have a 90-second transport deadline. The latter carries identifiers and requested profile metadata, not the assignment text. A reply to either query is not permission to start. `storage` is a separate read-only build operation; it cannot remove files or release a machine. There is no generic command or cleanup operation.

The version 2 envelope carries a fresh positive controller timestamp and the account's expected persistent state pseudonym outside the unchanged protocol v1 request. Only the first `hello` can omit the pseudonym. A confirmed probe binds the same state across both messages, pins it on first enrollment and stores the boot pseudonym separately. A changed boot alone is informational. Older registry entries without state evidence remain readable but do not qualify for work; a new explicit probe is required. Use matching gate and client versions. No fallback to an unbound session is permitted.
