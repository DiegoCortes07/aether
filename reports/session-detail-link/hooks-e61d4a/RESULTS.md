# Official AGY hooks follow-up — same bounded cycle

## Outcome

S1 source remains unchanged. S2 now has a documented exact conversation-ID event, but no documented launch-local hook configuration route compatible with the current launch contract. No binding code, security guard, global settings, project settings, or real AGY sessions were changed. Source correction rounds remain **0/2** for the approved continuation.

## Direct official evidence

Public pages fetched successfully with curl (HTTP failure checking enabled); HTML and extracted text retained beside this report:

1. https://antigravity.google/docs/hooks
   - SessionStart: **“Fires once when a new conversation session starts, before the first model invocation.”**
   - Common stdin field `conversationId`: **“The unique UUID of the active agent conversation.”**
   - CLI hook locations: **“Workspace level: .agents/hooks.json at your project root.”**, **“Global level: ~/.gemini/config/hooks.json.”**, and **“Plugin level: Packaged inside an installed plugin’s hooks.json file.”**
   - Critical exclusion: **“Hooks in ~/.gemini/antigravity-cli/settings.json aren’t loaded.”**
   - CLI payload app_data_dir: `~/.gemini/antigravity-cli`.
   - Handler configuration documents `type`, `command`, and `timeout`; it does not document a process-local hook-file override.
2. https://antigravity.google/docs/customization-discovery/
   - CLI workspace is **“the folder where you start agy, plus any folder that you add with --add-dir or /add-dir.”**
   - It reads customization directories from workspace folders and parents up to the repository root; personal scope is `~/.gemini/config/`.
   - Discovery manifests for skills/rules/agents/plugins live in the workspace or personal configuration. No launch-local hook manifest or environment override is documented.
3. https://antigravity.google/docs/cli/reference/
   - `--conversation`: **“Resume a previous conversation by ID.”**
   - `--add-dir`: **“Add a directory to the workspace (repeatable).”**
   - Configuration-key reference does not provide a hooks setting or hook-file override.
4. https://antigravity.google/docs/cli/using/
   - CLI settings are stored in `~/.gemini/antigravity-cli/settings.json`; certain settings support launch overrides.
5. Installed nonmutating `agy --help` (exit 0):
   - `--settings`: **“Settings for this session only, never saved: a JSON object of settings.json keys, inline or as a file path”**.
   - No `--hooks`, `--hooks-file`, `--plugin-dir`, or fresh conversation-ID flag is advertised.

These sources establish SessionStart identity, not hook-to-host launch ownership. In particular, passing a guessed `hooks` JSON object through `--settings` conflicts with the explicit documented settings.json exclusion and is not a supported implementation design.

## Repository evidence

- Exact source search `hooks\\.json|antigravity.*hook|AGY.*HOOK|hooks.*antigravity` under `src-tauri/src` returned no matches. No existing AGY hook configuration bridge was found.
- Existing protocol/telemetry observations from the previous RESULTS.md remain applicable: fresh AGY launches do not publish an ID, and passive telemetry identities come from conversation transcript directories.
- `git status --short` still showed only the prior three source/doc changes, parent task document and task scratch.

## Specific implementation blocker

The hook payload provides the correct UUID, but a hook must first be installed/routed to that exact AGY process. The documented installation locations are shared project/global/plugin configuration. Mutating those is outside this task and could affect unrelated/concurrent sessions. A static shared hook without a proven host launch capability is not ownership evidence. Neither cwd, timestamps nor arbitrary hook HTTP payloads should authorize a terminal link.

No additional Rust source module alone resolves that missing launch-local configuration route. There is therefore no narrow source-path expansion to request at this stopping point.

## Minimal bounded product alternatives (proposals only)

1. **Preserve launch semantics:** support automatic fresh AGY linking only once AGY documents a process-local hooks-file/plugin override. Then add an Aether-owned per-launch hook receiver and nonce-bound first-event transaction in `terminal/host/**`, with configuration in `terminal/protocol.rs`. Validate input size, UUID, nonce, launch lifecycle, exactly-once binding, foreign/taken sessions and concurrent launches; review as Risk item 2. Do not rely on unverified log patterns.
2. **Explicit managed-workspace mode:** offer an opt-in AGY launch mode that adds a fresh Aether-owned customization directory through documented `--add-dir`, containing the SessionStart hook. This avoids modifying the user's files but visibly adds another agent workspace and changes workspace/permission semantics. It is not a transparent duplicate-row fix and was not implemented. Before implementing, specify those semantics and verify hook process environment/nonce transport with synthetic tests; never assume that payload UUID alone proves ownership.

The existing exact `--conversation` resume route remains supported and tested; it does not solve fresh-session creation.

## Verification and discipline

- No behavior/source change in this follow-up, so no new RED/GREEN claim. Prior S1 RED/GREEN and full baseline comparison remain in `../continuation-7b49c2/RESULTS.md`.
- No full suite rerun, as instructed for unchanged source.
- Public documentation only; no private external session/configuration files read, no external settings written, no AGY session launched, no installer or dependency change.
- Public commands: `curl --fail --silent --show-error --max-time 30 <official URL>` for the four URLs above (exit 0); `agy --help` (exit 0). Text extraction was local Node processing of task-owned fetched HTML.
