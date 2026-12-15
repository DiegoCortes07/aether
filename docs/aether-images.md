# Images in AETHER's chat (aether-documents-and-images S4, S5)

A screenshot or any image can go into a message to AETHER, and the engine that answers receives the image itself, not
only a file path it cannot open.

## Attaching an image

In the TUI chat input:

- **Alt+V** pastes the clipboard's image (with no image, its text). Ctrl+V and a right click paste the clipboard's text
  first and its image when there is no text. The image is saved as a new PNG in the `pastes` folder of the data root
  (`docs/aether-tui.md`, "Image paste").
- **Drag a file onto the terminal, or paste its path**: a paste that is nothing but one absolute path, quoted or not, to
  an existing `.png`, `.jpg`, `.jpeg`, `.gif` or `.webp` file becomes the same chip. A path among other words, a relative
  path or another kind of file pastes as text.

Each image is one `[Image #N]` chip in the input. Enter sends the words with the marker `[Imagen #N]` where each chip
stood (N counts the message's images in the order they stand) and the files' paths apart. A message queued while a turn
runs keeps its images, Up takes it back with its chips, and `/retry` sends the images again. A message recalled from the
history (Up on an empty input with nothing queued) comes back as text: its markers no longer carry the images.

## Formats and limits

| Rule | Value |
| --- | --- |
| Formats | PNG, JPEG, GIF, WebP, recognised by the file's first bytes (the name's extension decides nothing) |
| Size | at most 5 MiB per image |
| Count | at most 5 images per message |
| Total | at most 15 MiB of images per message (in base64 they stay under the request size the providers accept) |
| File | a regular file; a symbolic link is refused |

Image bytes never count against the text input limit of the engine. A refused image is never dropped in silence: the
chat's note says which one and why when the message is sent (for example «No adjunté la imagen #2: no es una imagen PNG,
JPEG, GIF ni WebP.»), and the model reads the same under the user's words:

```text
mira [Imagen #1] y [Imagen #2]

[Imagen #1]: adjunta
[Imagen #2]: no se adjuntó: no es una imagen PNG, JPEG, GIF ni WebP
```

In a named chat Aether loads validated image bytes once. Moving or deleting the
source file does not remove the chat's copy. Do not attach sensitive images:
image bytes, including any embedded metadata, are not text-redacted or encrypted by Aether.

## Local retention

For an accepted image in a supported, persistent named chat, AETHER stores the checked media type and bytes in SQLite,
keyed by the exact saved user-turn ID. The visible transcript keeps a path-free `[Imagen #N]: adjunta` marker; rejected
attachments keep their existing refusal in the live turn but are not retained as image data. The existing per-image,
per-message count, and total-byte limits apply to each saved message and to each outgoing request, not the entire database. `/undo` and clearing the conversation remove media through
the user-turn deletion trigger. Unbound turns and private API turns do not save image rows. On follow-ups, new selections take priority. Recent historical images fit in the remaining budget, newest turn first.
They can therefore reach the next selected model. Vision-enabled native APIs
receive them with the original message; CLI transports label earlier blocks as
history. A fork or clone receives only the selected transcript prefix.

## Which engines see the images

The engine row's `vision` flag (`assistant/registry.rs`) decides, on the native turn every engine takes by default:

| Engine | How the image travels |
| --- | --- |
| `claude` (Claude Code) | image blocks (`base64`) before the text, in the stream-json user message |
| `openai` (Codex CLI) | one `--image=<file>` per image; the file is written from the checked bytes into Radar's assistant folder for the run and removed after it (`codex exec --help`: `-i, --image <FILE>...`, checked on codex-cli 0.175.0) |
| `agy` (Antigravity, ACP) | ACP `image` blocks, only when the agent's `initialize` answer advertises `promptCapabilities.image`; otherwise the note below |
| `anthropic-api` | Messages API `image` blocks (`base64`) before the text |
| `openai-api` | Chat Completions content parts: the text, then one `image_url` data URL per image |
| compat APIs (`local`, `openrouter`, `groq`, `kimi`, `zai`, `gemini`) | the same `image_url` parts; whether the chosen model understands them is the model's: a text-only model may refuse or ignore them |
| `deepseek` / `deepseek-flash` (native API) | text followed by image URL blocks |
| other DeepSeek models, `opencode` | no image is sent; the model reads the note below |

The note an engine without vision reads after the prompt, so it tells the user honestly instead of guessing:

```text
[El usuario adjuntó 1 imagen, pero este motor no puede verlas: díselo y pide que describa la imagen o que cambie a un motor con visión (/provider).]
```

A turn that falls back to the envelope loop (not the default) sends the images too: the `anthropic-api`, `openai-api`,
compat and local providers carry image blocks there (`Provider::run_streaming_with_images`), and the usage meter that
wraps them in the app (`assistant::usage::Metered`) passes them on; any other provider gets the note.

## Ephemeral tool-result images

Computer Use screenshots are separate from user attachments. A native MCP tool may return a bounded `image/png` block
beside its text. Aether keeps those bytes in memory for the current turn only; they are not written to chat media,
history, the portable journal, tool logs, or audit rows. Each tool image is capped at 384 KiB raw, and the MCP bridge
refuses an image result that would exceed its 1 MiB frame budget.

Direct API tool-result images are sent only to `deepseek-flash` and supported `anthropic-api` Claude models. DeepSeek
Flash also receives user-attached images; other DeepSeek models keep the existing text-only note. OpenAI Chat
Completions, compat engines, CLIs, and unsupported models continue to receive text-only tool results. No live-provider
probe is performed by fixture tests.

## Privacy

An attached image goes to the chosen engine's provider exactly like the message text: to Anthropic, OpenAI, Google
(AGY, Gemini), the compat API the user configured, or a local server. Nothing else reads or uploads it. Pasted images stay
in the data root's `pastes` folder; Codex's copy lives only for its run.

## Code and tests

- `src-tauri/src/aether/images.rs`: loading and checking (`load`, `attach`, `refusals`), the turn text, the unseen note
  and the wire shapes (`anthropic_content`, `openai_content`, `acp_blocks`); tests in `aether/images_tests.rs` use
  synthetic bytes and a 1×1 PNG made in the test.
- TUI: `tui/keys.rs` (rule 14: markers, `take_images`, `take_back_with_images`), `tui/clipboard.rs` (`image_path`),
  `tui/chat/panel.rs` (`submit_input_with_images`, queue, `/retry`, the refusal note).
- Engine: `Aether::say_with_images` (`aether.rs`), `EngineSnapshot::with_images`, `NativeRequest::images`, each runner
  (`assistant/native_api.rs`, `assistant_claude_native.rs`, `assistant_codex_native.rs`, `assistant_agy_native.rs`) and
  `Provider::run_streaming_with_images` for the envelope.

## Limitations

- No real provider was called: the tests use scripted servers and fake CLIs (synthetic images only), so each
  provider's acceptance of the blocks is unproven live.
- A provider may still refuse an image of its own accord (dimensions, a model without vision behind a compat row); the
  turn then fails with that provider's usual error.
- A message recalled from the input history carries its markers as text only.
- Codex reads images from files: each turn writes them as `aether-image-*` next to its working files and deletes them
  when the turn ends; if AETHER dies mid-turn they stay behind.
