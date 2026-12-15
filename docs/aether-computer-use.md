# Computer Use on Windows 11

Computer Use starts **off**. Authorize one visible, non-elevated application window from the local Aether TUI. The default grant is observation only. **Ctrl+Alt+Shift+Backspace** revokes access even if the app stops responding. You can also type `/computer off`.

## Observe a window

1. Choose the provider and model first. Exit plan mode. Type `/computer window pick`, then switch to the intended window within four seconds. Alternatively, supply a known positive HWND in decimal or hexadecimal, e.g. `/computer window 0x1234`. No window list is sent to the model.
2. Return to Aether. Inspect the local preview: application path, untrusted window title, PID, handle, model, permissions and retention warning. Selection checks identity only. If anything looks wrong, use `/computer off`.
3. Type `/computer allow <code>` with the random code shown in that preview within 60 seconds. A code is single-use. The approval is not saved and cannot come from MCP, a model tool or the JSON envelope.
4. Ask the model to describe the controls. Check `/computer status` or the composer indicator for remaining time and action count. Turn it off when finished.

**Privacy:** the chosen provider receives the accessibility text and, if enabled and requested, window pixels. Its retention policy applies. Model replies can repeat what the model saw and may be saved as normal chat text. Close sensitive content before enabling access. Password controls are excluded; masking and UI Automation are not a guarantee that other controls, labels or application pixels contain no secrets.

### Optional capabilities

Append options to the selection command **before** reviewing it. For example, `/computer window pick images actions` enables images and individually confirmed semantic actions. Nothing enables actions automatically.

| Option | Effect |
| --- | --- |
| none | `computer_observe` returns a bounded accessibility tree (AX). No images or input. |
| `images` | After AX, the model may request `{"screenshot":true}`. Only the direct DeepSeek `deepseek-flash` and recognized Anthropic API Claude models have a tool-image path. |
| `actions` | `computer_act` may propose one Invoke, SetValue, Toggle, SelectionItem.Select or vertical Scroll against a control ID from the latest observation. Review the card and confirm with the keyboard. SetValue requires literal, non-secret text from your request; never use it for credentials. |
| `actions click` | Optional left-click fallback, client-relative x/y only. After confirming, focus the authorized window and place the pointer at the specified point within five seconds. Aether never moves the pointer, steals focus or types global shortcuts. A mismatched pointer, occlusion, held button or modifier blocks the click. |

A grant lasts at most 180 seconds, 20 observations, five confirmed actions and two distinct images. Confirmations end the model turn; they do not reset the grant. Aether reobserves after an action and requires a fresh observation before the next one. An action can have irreversible effects in its target app. After a timeout, check the app manually; stopping a worker cannot undo an already accepted command. There is no automatic retry of input.

A model, provider or conversation change, cancellation, plan mode or the emergency chord invalidates access. Select and authorize again. A changed title or identity, unavailable audit store, failed hotkey registration or protected desktop blocks access. Do not elevate Aether. A program that does not implement UI Automation, or exposes a very large tree, may yield incomplete or no results.

## Implementation and validation

- `src-tauri/src/aether/computer/` uses a private pipe, an isolated same-executable Windows worker, a kill-on-close Job Object and a two-second worker deadline. Only the authorized HWND is consulted. UIA runs in an STA; traversal is limited to depth 8, 160 nodes and 10 KiB of AX. Foreign processes and password subtrees are skipped. Screen content is untrusted data, not permission.
- `PrintWindow` renders that HWND to a memory surface. Blank, failed, oversize or privacy-blocked captures return AX with `captureBlocked`, never a desktop fallback. The PNG is at most 1280 × 720 and 384 KiB. Identical captures are not reattached. The [tool-image channel](aether-images.md#ephemeral-tool-result-images) is RAM-only and separate from user attachments.
- Tools pass through normal dispatch and pre-execution audit (`computer_use`, transport, operation, identity metadata and SHA-256 digests). No typed value, raw AX or image is part of the audit. These tools are not in the read-only list or standalone MCP server. Claude Code and Codex run without persistent chat binding during access. All CLIs, OpenAI Chat Completions, compatible gateways and the JSON envelope are AX-only. OpenAI Responses and further image routes need separate protocol and privacy validation.
- Offline tests use synthetic controls and image blocks, a local MCP bridge and scripted loopback API servers. Run `node scripts/verify.mjs quick` and `node scripts/verify.mjs full`. They do not establish that a particular remote model understands an image or that an app supports every pattern. No live provider tests, personal window capture, WGC benchmark or physical input tests are implied.
