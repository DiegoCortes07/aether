# Trusted Codex agent node

The agent role is a separate, opt-in Linux account for fresh Codex tasks. It is
not the build-node role: policy and durable state use separate paths, and the
agent account refuses to start if it finds the build policy or state under its
home. No browser login, cloud resource, or account is created by Aether.

## Provisioning by the operator

1. Create a dedicated Linux user for trusted Codex work. Do not use the build
   account or `root`. Enable persistent user systemd services (linger) so the
   supervisor survives an SSH disconnect. `systemctl --user is-system-running`
   must answer `running` for that account: with `degraded`, or without linger,
   the probe reports `systemd=false`.
2. Install a specific trusted `aether-node` and Codex CLI version. In that
   account, complete Codex's official interactive login manually. Aether does
   not inspect or copy login/session files. Confirm that this account is
   authorized for the intended subscription use; the node does not query
   billing or prove that an account cannot incur charges.
3. Configure the operator-owned `/home/<user>/.config/aether-node-agent/`
   directory as mode `0700` and `policy.json` as `0600`. The home directory and
   `~/.config` must belong to the account and not be writable by its group or
   others. Over SSH, an unusable policy ends the session without an answer, so
   Aether shows the same transport error as for a refused key. To tell them
   apart, send `{"op":"hello","v":1,"rid":1}` to `aether-node agent-serve` in a
   local shell of that account: it answers `agent_policy_unavailable`. Keep it separate from
   `~/.config/aether-node/policy.json` and `~/.local/state/aether-node`.
   The strict policy contains `version: 1`, a machine alias, operator-chosen
   `sessionAlias`, exact `codexVersion`, absolute `codexPath`, optional absolute
   `codexHome`, explicit `model`, `network: true`, `spending: false`, and a
   lowercase-hex project map with each project's local bare-repository path.
   The session alias is a display/authorization label, not a session ID.
4. Provision a dedicated SSH key whose forced command is
   `/usr/local/bin/aether-node gate --client <registry> --role agent` as shown by
   `/equipos preparar <alias> agent`. Disable forwarding and
   interactive shell access for that key. The PC continues to request the
   fixed `/usr/local/bin/aether-node serve` command; the per-key [gate](gate.md)
   checks the registry and selects the agent protocol. Never put a private key in policy or send it to Aether.
5. Pin the node's `ssh-ed25519` public host key and verify its SHA-256
   fingerprint through an independent trusted channel before probing.

## Protocol and execution

Each forced command accepts one bounded JSON v1 request and EOF. A probe reports role `agent`,
allowlisted projects, `aether-node`, `codex`, and `git`, exact Codex version,
operator session alias, explicit model/network policy, and `spending: false`.
The agent endpoint supports `agent_start`, `agent_status`, `agent_cancel`,
`agent_result` and `agent_recv` ([sealed results](agent-result.md));
each control request binds the same run, epoch, attempt 1, and spec digest.

`agent_start` requires the matching session alias, Codex version, and model,
plus frozen `AgentSpec` bytes and an exact-byte `Approval`. The node checks the
project and full commit against its local bare repository, materializes only
that commit, and starts one bounded systemd user unit. Codex receives the
user-provided summary on stdin with fixed `codex exec --json --sandbox
workspace-write --model <policy-model> -` arguments. It does not resume or
import a previous transcript and never uses a sandbox-bypass flag, caller
argv, fallback model, or automatic retry. The environment is cleared; only
the trusted account's home, fixed system path, locale, and explicitly
configured `CODEX_HOME` are passed.

The authenticated `agent_start` envelope fixes the clock origin before policy,
repository, or version checks. Raw local starts use a local origin instead. A
private seal binds that origin to the exact run, attempt, spec digest, and
kernel boot; it is published with the accepted status and is never renewed.
The worker checks the sealed `CLOCK_BOOTTIME` budget before preparation, again
after checkout immediately before spawning, before sending the summary, and
while polling Codex. Missing, expired, inconsistent, or rebooted clocks fail
closed; an old accepted record never receives a new budget.

The model network is explicitly enabled because Codex needs its service; the
policy requires `spending: false`, but this is an operator-owned policy claim,
not a billing guarantee. The node never accepts an API key as an environment
override and never queries account usage. A recognized explicit quota error is
reported as `state: "waiting"`, `reason: "quota"`, and
`quota_until_ms: null`; it is not success, and Aether does not retry or switch
models. `agent_cancel` can end a quota-waiting record without erasing its quota
reason or exit code. Unknown errors remain failures or uncertain results. Logs
and durable state remain private to the agent account.

The worker serializes its transition out of `accepted` with cancellation and
checks the policy fingerprint, exact spec, consent, and deadline again after
checkout. A lost reply does not permit a relaunch. A cancellation arriving
first leaves a durable fence for the same run and digest. A stop of a running
unit stays unresolved unless that unit is observed inactive. No log or raw
provider diagnostics are included in responses.

The worker compares the entire approved policy, including `codexPath` and
`codexHome`, just before spawning. If checkout, log setup, version, policy or
process creation fails **before** the task process exists, the same
`accepted`/`running` attempt may be marked `ended/agent_failed`. No exit code
is invented. A concurrent cancellation or stop takes precedence.

Once the child may have received the task, a delivery or wait error does not
prove termination. Input writes and child supervision are deadline-aware; a
clock failure or expiry stops the child and exits the wrapper so systemd kills
the remaining unit cgroup. The worker cannot report success or trigger a replacement.
The existing systemd `LimitFSIZE` caps each file, including the private
JSON log, at 64 MiB. It is not a total disk quota.

The checkout and the separate return baseline contain only history reachable
from the approved commit, not every object in the project mirror. This is a
Git data boundary, not account isolation. The agent still needs a dedicated,
trusted account and the existing per-file limit applies during preparation.
Before a new attempt, the agent role checks the physical Git object files,
including pack files, against the 64 MiB limit. It repeats the bounds during
copy, without writing an extra byte at the ceiling. A failed screen is a
pre-launch refusal (`agent_source_limits`), not quota exhaustion. If preparing
a dedicated bare mirror, use small packs (for example, target 48 MiB) and
check the actual sizes; an individual large object may defeat the target.
Aether does not rewrite the operator's mirror or relax the service limit.

## Limits

- This is a one-shot Codex profile, not a general CLI runner or session
  migration mechanism.
- No real Codex session, SSH connection, or remote account was accessed during
  implementation. A manual trusted-machine pilot remains necessary.
- The operator must separately verify the account's spending mode and ensure
  the dedicated account contains only the intended Codex session.

Quota handling requires a nonzero exit code and an authoritative final
structured provider error in the last MiB of the private JSON stream. It
accepts the existing explicit provider codes or recognized message prefixes
only on a typed `error` or `turn.failed` event. Earlier quota errors cannot
override a later completion, unrelated error, malformed record or truncated
final event. A signal-only exit, tool output, model prose, unsafe/replaced log,
or ambiguous tail remains a failure, not a reason to retry. No restart time is
inferred from prose.

## Optional source import

A project may opt into [Git pack quarantine](incoming.md) with `"allowImport": true`.
This is off by default and independent of the build account. Only `put` can use
a 1 MiB frame; agent operations keep the 128 KiB bound. An import is not a grant
to start Codex. The exact project, agent machine, role and approved commit
are checked again before materialization.
