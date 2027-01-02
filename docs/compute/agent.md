# Trusted agent node

The agent role is a separate, opt-in Linux account for fresh tasks of Codex, Claude,
Antigravity, OpenCode or Gentle Shell. It is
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
   Other agents of the same account go in `agents`, by the id Aether gives them.
   Leave the Codex fields out if the account has no Codex:

   ```json
   "agents": {
     "claude": {"path": "/home/<user>/.local/bin/claude", "model": "opus", "sessionAlias": "work"},
     "agy": {"path": "/home/<user>/.local/bin/agy", "model": "gemini-4-neon-high", "sessionAlias": "work"},
     "opencode": {"path": "/home/<user>/.opencode/bin/opencode", "model": "provider/model", "sessionAlias": "work"},
     "gentle-shell": {"path": "/home/<user>/.local/bin/gentle-shell", "model": "claude-bridge/claude-sonnet-5-5", "sessionAlias": "work"}
   }
   ```

   `version` is optional there: these programs update themselves, so the node reports
   the installed version and each start must name the one installed at that moment.
   `home` selects another login folder for Claude and Gentle Shell. Antigravity and
   Gentle Shell need `/usr/bin/bwrap`. So does every agent when resumed interactively.
   The optional `terminal` policy flag defaults to `false`; enable it only for a
   trusted operator allowed to interact with the account's agents.
4. Provision a dedicated SSH key whose forced command is
   `/usr/local/bin/aether-node gate --client <registry> --role agent` as shown by
   `/equipos preparar <alias> agent`. Disable forwarding and
   interactive shell access for that key. The PC continues to request the
   fixed `/usr/local/bin/aether-node serve` command; the per-key [gate](gate.md)
   checks the registry and selects the agent protocol. Never put a private key in policy or send it to Aether.
5. Pin the node's `ssh-ed25519` public host key and verify its SHA-256
   fingerprint through an independent trusted channel before probing.

## Protocol and execution

Each `serve` command accepts one bounded JSON v1 request and EOF. A probe reports role `agent`,
allowlisted projects, `aether-node`, `codex`, and `git`, exact Codex version,
operator session alias, explicit model/network policy, and `spending: false`.
The agent endpoint supports `agent_start`, `agent_status`, `agent_cancel`,
`agent_result`, `agent_recv` ([sealed results](agent-result.md)), and the
provider authentication operations `agent_auth_status`, `agent_auth_start`,
`agent_auth_poll`, `agent_auth_input`, and `agent_auth_cancel`;
each run control request binds the same run, epoch, attempt 1, and spec digest.

When `hello.caps` includes `agent_steps`, send `run`, `attempt`, `epoch`, `spec_sha`
and `after` (logical byte offset, initially 0) to follow the agent even while it works.
The result is `{steps: [{kind, text}], next, more}`. Kinds are `says`, `thinks`,
`runs`, `edits`, `prints` and `fails`. Use `next` as `after` even for an empty
page. Read again immediately if `more` is true; otherwise wait for the next poll.
Incomplete records and unfinished Antigravity messages wait at their start.
OpenCode tool parts show selected actions and their output or error, not queued
input or raw argument objects. A matching call ID avoids repeating the command
when a running tool finishes.
`agent_steps_unavailable` can mean a concurrent log change, not agent failure.

Each read covers at most 8 MiB plus one boundary byte (up to 64 KiB of
lookbehind for OpenCode and Antigravity deduplication). Malformed or oversized
records can be skipped; an event too large for one page can be shortened. A page
is under 512 KiB with at most 128 steps of up to 6000 characters each. As with
build logs and final answers, terminal escapes are removed. Treat every step
as untrusted display text, never as an instruction or evidence of run status.

The supervisor drains both child output pipes concurrently for every profile,
including Codex. It keeps an append-only prefix of up to 56 MiB in `agent.log`,
including the session ID. Beyond it, `agent.live` exposes a rolling window of
the most recent whole records (8 MiB plus a 32-byte header) **before EOF**.
A slow reader that missed evicted records receives one `prints` notice per gap
before the retained activity, in the radar and the terminal. Always use the
returned `next`: it can advance past a gap or exceed the physical log length.
Claude's cloud terminal starts at the oldest retained record, rather than
the near-live 2 MiB cursor used by the other agents. It pages the retained
prefix and rolling tail forward before following new output, with each page
under 512 KiB and at most 128 projected steps. The source log is capped at
64 MiB; a prefix evicted from the rolling window remains an explicit gap, not
reconstructed. In a plain cloud observer, use `PageUp` or the wheel to look
back through the pane's retained lines, `PageDown` to move forward and `End`
to return to live output. For history mode, press `Ctrl+B` then `[`; `Home`
jumps to the oldest line in the pane, `/` searches and `q` or `Esc` exits
history mode. Interactive alternate screens keep their own keys. `Ctrl+C`
in the cloud observer exits only the view, not the agent.
On completion the ordered tail is appended to the
main log and only the cursor mapping remains in `agent.live`. The live window
never decides success, quota or which conversation to resume.

Stderr is drained throughout but only its final 4 KiB are kept in the private
`agent.err` file. The systemd file
size limit remains in force. A run is not reported complete unless both streams
reach EOF and their evidence is flushed; if a descendant keeps a pipe open, the
supervisor waits at most ten seconds for both drains and reports an uncertain
outcome rather than claiming success.

An individual output record may be up to 8 MiB, including its newline. This
supports multi-megabyte final answers while keeping the record buffer bounded.
If a record cannot be retained and no later provider answer or error replaces
it, the final log records a fixed capture diagnostic; a later ordinary close
alone cannot turn that into a successful or stale answer. OpenCode text fragments
count as a single reply: if its beginning was lost, a later fragment cannot
stand in for the whole answer. `agent_answer` clips
long valid replies to 6000 characters and sets `cut`. When the process actually
terminates with `SIGXFSZ`, the supervisor records it in a separate, exclusively
created private `agent.signal` file. The answer includes the signal alongside a
provider error without appending unrelated stderr. Older attempts without that
file still load. Neither exit code 153 nor stderr text alone proves a signal.

`agent_answer` returns what the agent said last, only once the attempt has ended,
waits for quota or was suspended: at most 6000 characters of its closing message,
or of the error its provider gave (`failed`), without control characters. An
attempt that failed without telling why in an event gives the end of its error
output instead, up to 4 KiB of `agent.err`, a private file next to `agent.log`.
When `hello.caps` includes `agent_answer_diagnostics` and the attempt ended in
`agent_failed`, `agent_answer` always reads `agent.err` alongside structured
provider errors (including pre-spawn failures written before `agent.log` exists),
redacts failed `text` and `stderr` outbound, and adds optional `stderr`,
`stderr_cut` (when non-empty and distinct from `text`), `signal` (for confirmed
`SIGXFSZ`), and `error_kind: "auth"` (for recognized 5-provider authentication
failures). Successful and non-`agent_failed` responses omit these additive fields.
`cut` says that there was more. It is untrusted text that proves nothing about the
work, and the client shows it as a quote. An already admitted terminal observer
also sees a confirmed file-size signal. On a missed final failure page, that
observer retries twice at the same cursor, checking the original authorization
and visit each time. A persistent miss gets an explicit notice before closing;
an active run simply continues polling. `sources` says which commits of an
allowed project this account already has ([protocol](node.md#protocolo-v1)).
[`usage`](node.md#protocolo-v1) measures the machine without running any agent.
All of them are listed in `hello.caps`.

## Provider authentication verification and guided login

When `hello.caps` includes `agent_auth_status`, `agent_auth_status` (optional
`profile` filter) runs strictly allowlisted, headless, non-interactive checks
for Codex, Claude, Antigravity, OpenCode, and Gentle Shell using a cleared
headless `auth_env` (no D-Bus or ambient API keys). Matching mission
containment, Antigravity, OpenCode, and Gentle Shell execute probes and guided
login inside `contained_for_auth` (`bwrap` with `/run/user/<uid>`, node state,
`~/.ssh`, and `~/.config/aether-node-agent` masked via `--tmpfs`), while Codex
and Claude execute directly with `auth_env`.
Each provider reports an explicit `AuthState` (`ready`, `needs_login`, `expired`,
`unconfigured`, `missing_binary`, `version_mismatch`, `headless_env_blocked`,
`probe_timeout`, `error`, or `unknown`), a short `reason_code`, redacted `detail`,
and whether guided login is supported. Never trust binary presence alone as
authentication readiness.

When `hello.caps` includes `agent_auth_login`, the host may orchestrate one
confirmed guided login session at a time per agent account (`refused/auth_session_busy`
if another `aether-auth-*.service` is active):

- `agent_auth_start` (`profile`, 32-hex `session_id`, optional `provider`,
  `ttl_s` clamped to `60..=600`, default `300`) starts a dedicated transient
  systemd unit running the provider's allowlisted official login command inside
  a 240-column PTY (`aether-node agent-auth-login`, local-only), wrapped in
  `contained_for_auth` (`bwrap`) for Antigravity, OpenCode, and Gentle Shell
  and with headless `auth_env` directly for Codex and Claude. No arbitrary
  shell or caller argv is accepted.
- `agent_auth_poll` (`session_id`, `after`) returns incremental redacted output,
  parsed `state` (`starting`, `awaiting_browser`, `awaiting_code`, `completing`,
  `succeeded`, `failed`, `cancelled`, `timed_out`), optional allowlist-validated
  `https://` `url` (checked by both node and PC against per-provider auth host
  allowlists; wiped on terminal states), optional `user_code`, `prompt`, and
  `prompt_kind` (`code`, `callback_url`, `choice`, `enter`). A session reaches
  `succeeded` only when the login process exits `0` **and** a post-exit
  `agent_auth_status` probe confirms `state: "ready"`.
- `agent_auth_input` (`session_id`, single-line `input` <= 2048 B) delivers a
  verification code, callback URL, choice, or Enter confirmation to the PTY
  supervisor over a `0600` `SOCK_SEQPACKET` Unix socket verified via `SO_PEERCRED`.
  The node and PC zeroize the input immediately, suppress echoed input from
  `output.log`, and never persist user codes or OAuth callback URLs to disk,
  chat history, or model context.
- `agent_auth_cancel` (`session_id`) stops the login unit and cleans up its
  runtime socket/state idempotently.

When `hello.caps` includes `agent_handoff`, a frozen `AgentSpec` may carry an
optional `handoff`: the whole brief of the task, up to 64 KiB in several lines.
The agent receives it instead of `summary`, which stays as the short name of the
task. It is part of the approved bytes and digest; a spec without one keeps the
bytes it always had. An older node refuses the field as `invalid_agent_spec`
before admitting anything, so the client does not send it without the capability.

When `hello.caps` includes `agent_repair`, a frozen `AgentSpec` may also carry
optional `repair: true` (omitted when `false` to preserve v1 bytes and digests).
In repair mode the node replaces the interactive build prompt guidance with
concise non-interactive repair guidance so automated Cloud Delivery rounds apply
the minimal fix and exit cleanly without asking interactive questions. When
sealing results (`agent_result`), tracked source files keep full `portable_path`
and `eligible_blob` checks while the credential-name filename heuristic applies
only to newly created untracked files. Multi-parent merge commits are supported
as `source_sha` and seal a single-parent repair delta on top of that merge commit.

`agent_start` requires the matching session alias, Codex version, and model,
plus frozen `AgentSpec` bytes and an exact-byte `Approval`. The node checks the
project and full commit against its local bare repository, materializes only
that commit, and starts one bounded systemd user unit. Codex receives the
user-provided summary, or the handoff, on stdin with fixed `codex exec --json --sandbox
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
unit stays unresolved unless that unit is observed inactive. No log is
included in responses, and an error of the provider or of the program only as
the closing message of `agent_answer`.

The worker compares the entire approved policy, including `codexPath` and
`codexHome`, just before spawning. If checkout, log setup, version, policy or
process creation fails **before** the task process exists, the same
`accepted`/`running` attempt may be marked `ended/agent_failed`. No exit code
is invented. A concurrent cancellation or stop takes precedence.

Once the child may have received the task, a delivery or wait error does not
prove termination. Input writes and child supervision (both autonomous workers
and interactive terminal visits) are deadline-aware. When the sealed execution
budget proves the 4-hour permit elapsed on the same boot, the worker stops the
child and records `state: "ended"`, `reason: "permit_elapsed"`, `exit_code: null`
before systemd `RuntimeMaxSec` tears down the unit cgroup. If systemd stops a
running or attended unit before the wrapper can write, `agent_status` and
`agent_visit` reconcile it to `ended/permit_elapsed` only after confirming the
unit is inactive and the sealed budget on the same kernel boot has elapsed;
reboots, doubtful clocks, or pre-expiry crashes remain `uncertain`. The worker
cannot report success or trigger a replacement.
The existing systemd `LimitFSIZE` caps each file, including the private
JSON log, at 64 MiB. It is not a total disk quota. For both unattended and interactive Codex,
the node starts the configured program with `SIGXFSZ` ignored. A direct
executable that keeps this setting can handle `EFBIG` instead of being killed
by a write past the limit. The write still fails. Launchers such as Node.js
can reset signal handling in their children. Piping unattended output protects
the two streams captured by Aether, not files the CLI writes independently.

If the supervisor actually observes `SIGXFSZ`, it reserves space for that fact
in the private 4 KiB diagnostic tail and leaves the exit code absent. A launcher
can instead report **exit code 153**. On Linux this is consistent with 128 + 25,
but does not prove that a signal was sent or identify which file was involved.
The failure report keeps this distinction even if the last message was a plan,
not an error. Neither case authorizes a retry or a larger file limit.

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

## The five agents

| Agent | Fixed start | Confinement |
|---|---|---|
| Codex | `exec --json --sandbox workspace-write` | its own: writes in the checkout, commands without network |
| Claude | `--print --output-format stream-json --permission-mode acceptEdits` | its own sandbox, required: it refuses to start without it and cannot leave it |
| Antigravity | `--input-format stream-json --mode auto --sandbox` | its own terminal sandbox inside the one of the node |
| OpenCode | `run --model <provider/model> --format json` (stdin) | the node's sandbox; configure the provider in the VM account first |
| Gentle Shell | `-- --print --mode json --session-dir <attempt>/sessions --no-mcp` | only the one of the node |

The confinement of the node uses `bwrap`: the system and the account are read-only
except the checkout, the temporary folder, the login folders of the agents and
Gentle Shell's private session directory for this attempt. The
node policy, the other runs, `~/.ssh` and the session bus are not there. It does
**not** cut the network, so a command started by Gentle Shell can reach the internet
and read the login of its own account. Use a dedicated account.

On a first launch with the default agent home, the node prepares missing
directories **after** it rechecks the permit and before it builds the final
mounts. For Antigravity these are `~/.gemini` and `~/.cache` (giving autonomous
runs and guided auth runs the same private home directories); for Gentle Shell
these are `~/.gentle-shell`, `~/.pi`, `~/.local/share/gentle-shell` and `~/.cache`;
interactive Codex only needs `~/.cache` prepared. New directories are private (0700). The node does not
change existing permissions, follow links or create a custom login directory.
An interactive takeover checks the existing directories before it reserves a
visit or stops the autonomous agent. It rejects directories owned by another
user or writable by the group or others.
Neither the account home nor the parents `~/.local` and `~/.local/share`
become writable mounts. This prepares storage, not a provider login.

Only Codex is judged by its exit code alone. The others can leave with zero after an
error, so their last event must also say that the turn finished; otherwise the run is
`agent_failed` without an exit code. Partial events are left out of their log, and a
very long session loses ordinary events instead of stopping at the size limit.

A changed policy starts nothing that was approved under the previous one. Runs that
were already there can still be followed, cancelled and collected.

Antigravity launches with `--mode auto --sandbox` inside the node's `bwrap`
confinement so edits and sandboxed commands (such as tests and builds) do not
stall on per-command prompts. Both CLI flags and Antigravity rule changes take
effect per launched session: an already-running session must be restarted or
relaunched after updating rules on the VM or upgrading `aether-node`.

## Resuming an agent

La propuesta debe seguir vigente al iniciar el agente. Una vez iniciado, puedes
abrir la terminal, volver a conectarte o retomar una conversación que terminó
con éxito aunque haya caducado la propuesta. Solo queda el tiempo del permiso
y del presupuesto originales: abrir la terminal no reinicia el reloj ni permite
relanzar el encargo o retomar uno fallido.

Si el agente falla mientras lo observas, la misma visita puede mostrar los
últimos pasos y el código de salida aunque haya caducado la propuesta. Se
vuelven a comprobar el permiso, el presupuesto, la política y la identidad
del encargo. La vista se cierra sin ofrecerte el control. No se puede abrir
una visita nueva al encargo fallido.

Each start still creates a fresh conversation. Conversations persist on the VM,
including Claude's normal session history. Gentle Shell stores its history beside
rather than inside the checkout. Neither a session path nor a resume ID is a
client option. The node takes the first valid session identifier from this attempt's private
`agent.log` (up to 64 MiB): Codex `thread.started.thread_id`, Claude `session_id`,
Antigravity `conversation_id`, OpenCode `sessionID` (a `ses_` ID rather than a UUID) or Gentle Shell `session.id`. Without it the node
cannot resume; it does not start another conversation instead.

The terminal supervisor keeps systemd's private devices and uses bubblewrap to
mount a fresh devpts instance, not the host's terminal devices.
All interactive profiles keep the policy model and run under bubblewrap with a
private PID namespace and fresh `/proc`, retaining the controlling terminal.
The node refuses linked mount paths or a missing bubblewrap binary.

| Agent | Interactive arguments (plus `--model <model>`) |
|---|---|
| Codex | `resume <id> --sandbox workspace-write --ask-for-approval on-request` |
| Claude | `--resume <id> --permission-mode acceptEdits --strict-mcp-config --settings <required sandbox>` |
| Antigravity | `--conversation <id> --mode auto --sandbox` |
| OpenCode | `--session <id>` |
| Gentle Shell | `--isolated -- --session-dir <attempt>/sessions --session <id> --no-mcp` (`--home <folder>` replaces `--isolated` when configured) |

## Checking a candidate on an authorized build machine

Use the [external validation procedure](../development.md#validación-en-otra-máquina)
on the exact candidate, including the Linux node and the desktop client. A
desktop-only run does not exercise the node's pipes, file limits or PTY.

1. Run the node's bounded-output and file-limit regressions. Check the actual
   Codex executable and any wrapper separately: a wrapper may reset signals.
   Follow and reopen a still-running job past the live-prefix boundary and
   check that its last steps do not replay at EOF. Confirm the limit is unchanged,
   stderr is bounded and a failed last turn is
   neither success nor a quota retry. Distinguish an observed signal from 153.
2. With separate permission for the VM pilot, choose each of the five agents
   on an eligible account, including one absent from the PC. Check the approved
   task and model on the target. An unavailable profile must not fall back.
3. Observe a multi-step task **before it finishes** in the radar and terminal.
   Open two similarly named jobs by their distinct IDs, detach and reopen one.
   Confirm closing the view does not cancel the job, no input is sent on open,
   and only a confirmed takeover resumes the original session.
4. Exercise a failed attempt and a revoked or expired permission. Check the
   diagnostic without reopening a failed run, changing accounts or exposing
   raw logs. Record any missing profile, platform or authorization as untested.

## Limits

- These profiles are not a general CLI runner or session migration mechanism.
- Each cloud agent attempt is bounded by its own 4-hour active execution permit
  (independent of VM auto-stop); opening an interactive terminal does not extend
  that clock.
- Missing provider CLIs (for example OpenCode) must be installed on the VM and
  registered by re-running `aether-vm.sh` or `cloud_machine(action="prepare")`;
  guided `auth_login` only authenticates profiles already installed and
  configured in policy.
- Autonomous `agent-exec` units run with `PrivateDevices=yes` without a fresh
  `devpts` mount, and Claude enforces its own nested sandbox. Launching nested
  PTY/TUI processes (such as Aether's terminal screen) inside an autonomous
  Claude session can therefore fail depending on the VM kernel/namespace setup
  (even if `tmux` works in a given run).
- `agy --input-format stream-json` has no verified interactive approval-reply
  wire schema in this repository yet; autonomous VM tasks rely on
  `--mode auto --sandbox` and require external Linux VM validation of `agy` CLI.
- Claude, Antigravity and Gentle Shell were tried without a screen on a PC. Their
  confinement on a node with a real login is still to be observed.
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
This is off by default and independent of the build account. Only `put` and
`agent_start`, whose handoff has its own limit, can use a 1 MiB frame; the other
agent operations keep the 128 KiB bound. Incremental `put` uploads may base on
either a commit in `sourceBare` or an already-verified prior import of the exact
same machine, role, and project. An import is not a grant
to start Codex. The exact project, agent machine, role and approved commit
are checked again before materialization.
