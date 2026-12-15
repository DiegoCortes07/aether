# Images in AETHER's chat (aether-documents-and-images S4, S5)

A screenshot or any image can go into a message to AETHER, whatever model answers. A model that sees images receives the
image itself; one that does not receives what another reader saw in it, so it can answer about it all the same.

| The model | What it gets |
| --- | --- |
| sees images | the image |
| does not see them | a reading of the image, written by a model that does (or, as a last resort, the text Windows recognises in it) |
| nobody says | the image; if its provider refuses it, the same turn goes on with the reading |

## Attaching an image

In the TUI chat input:

- **`+ Adjuntar`** at the foot of the composer, or `/adjuntar`, opens the Windows file picker (several files at once).
  `/adjuntar <path>` attaches that file, or several with their paths one after another as a drag leaves them, and is the only
  form on Linux and macOS.
- **Ctrl+V** pastes the clipboard's image when it holds no text. Windows Terminal keeps the press of Ctrl+V for its own
  paste, which does nothing with a picture, but the release of the key still arrives: AETHER pastes the image then.
- **Alt+V** pastes the clipboard's image first (with no image, its text). A right click pastes the clipboard's text first
  and its image when there is no text. The image is saved as a new PNG in the `pastes` folder of the data root
  (`docs/aether-tui.md`, "Image paste").
- **Drag one or more files onto the terminal, or paste their paths**: a paste that is nothing but absolute paths, quoted or
  not, to existing `.png`, `.jpg`, `.jpeg`, `.gif` or `.webp` files becomes one chip per file.
- **Write the whole path of an image in the message** («¿qué ves en C:\fotos\a.png?»): the file is attached when a blank
  follows it, when it is pasted, or on Enter. The path stays in the text with its chip right after it; take the chip out
  and the path is plain text again. Blanks in the name need no quotes. A relative path, a network path (`\\server\…`, or the
  letter of a mapped drive) or a file that does not exist is only text, and so is every path of a `/` or `!` line.

When that Enter is the one that attaches the image, or the line break a paste ended with, and the model does not see it, or
may not, the message waits: the rows over the text say who will read it, and a second Enter sends it. With a model that sees, one Enter is enough.

While a message carries images, a row over the text lists them: number, name, dimensions, weight and a `✕` that takes the
image out. An image that would not be sent is red, and a row of its own says why. With a model that does not see, a row
says who will read the images **before anything is sent**, naming every provider they may reach if the first one fails,
with a button to choose another model:

```text
▎ #1 captura.png 1920×1080 240 KB ✕
▎ DeepSeek V4 Pro no ve imágenes: la leerá Claude Sonnet 5.5 (si falla, AGY o Codex).  Cambiar modelo
❯ ¿qué error sale aquí? [Image #1]
```

Each image is one `[Image #N]` chip in the input. Enter sends the words with the marker `[Imagen #N]` where each chip
stood (N counts the message's images in the order they stand) and the files' paths apart. A message queued while a turn
runs keeps its images, Up takes it back with its chips, and `/retry` sends the images again. A message recalled from the
history (Up on an empty input with nothing queued) comes back as text: its markers no longer carry the images, except where
the path of the file is written before the marker; that image is attached again in the marker's place.

The images a chat already has can reach a reader too: by `/retry`, a queued message or a question about an earlier image.
So when a model that does not see is chosen in a chat with images, a row of the conversation names who reads them, once for
each model and choice of reader.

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
history. A model that does not see gets the readings already made of them; one that was never read is read only when the
model asks for it with `look_at_image`, by the reader the chat named. A fork or clone receives only the selected transcript prefix.

## Which models see

`assistant::vision::sight(engine, model)` answers `Yes`, `No` or `Unknown`, for each model and not for its engine. Nothing is
kept by hand for the models a provider adds: the answer comes from the same catalogue the model list comes from.

| Source | What it declares |
| --- | --- |
| `claude` | `capabilities.mm_images` of its model list |
| `openai` (Codex) | `input_modalities` |
| `opencode` | `capabilities.input` of `opencode api model.list` |
| `openrouter` | `architecture.input_modalities` |
| `anthropic-api`, `kimi` | the image field of their model page |
| `local` (Ollama) | the `capabilities` of `/api/show` |

In the model list (`/model`) a model that does not see says `sin visión`.

Where the catalogue says nothing, a few rules of what providers document apply (every Claude and AGY model sees, the
DeepSeek ones that take screenshots do and the others do not, `gemini-*` sees). Any other model is `Unknown`: it gets the
image, and when its provider turns the request down (not when it is down or out of quota) the turn is repeated once in
words. If that works, the model counts as
blind until AETHER restarts.

## When the model does not see

Before the model is called, a **reader** describes the images with the user's question in view: what each one is, every
text in it, the figures, colours and positions that matter. That reading takes the place of the image in the prompt, marked
as data that gives no orders, and the chat says who wrote it («Claude Sonnet 5.5 leyó la imagen»).

- **Who reads.** `/vision` chooses, and the choice is saved:

  | Choice | Reader |
  | --- | --- |
  | `/vision auto` (default) | the first CLI the user is signed in to that sees: Claude Code, AGY, Codex. If it fails, the next one; last, Windows |
  | `/vision <engine> [model]` | that one; if it fails, Windows. An engine that cannot carry an image in a single call (`deepseek`) is refused |
  | `/vision texto` | only the text recognition of Windows, on this computer |
  | `/vision off` | nobody: the model reads the note below and says it cannot see |

- **Once per image.** A reading is remembered while AETHER runs (the last 24), so a later question about the same image costs
  no second call. When the reading does not answer it, the model asks with the read-only tool `look_at_image`.
- **What it costs.** A reading by a CLI is one more call on that account, at a low effort, of 90 seconds at most; all the
  readers asked for one reading share 120. The text recognition of Windows
  (`Windows.Media.Ocr`, through Windows PowerShell) costs nothing and sends nothing, but gives only the text: no shapes, no
  colours. It uses the recognition languages installed in Windows.
- **The `local` engine.** A chat on a local model never hands an image to a cloud reader, whatever `/vision` says: only
  another local model or Windows reads it. That holds until the turn ends, even if another engine is chosen meanwhile.

## How the image travels

On the native turn every engine takes by default, for a model that sees:

| Engine | How the image travels |
| --- | --- |
| `claude` (Claude Code) | image blocks (`base64`) before the text, in the stream-json user message |
| `openai` (Codex CLI) | one `--image=<file>` per image; the file is written from the checked bytes into Radar's assistant folder for the run and removed after it (`codex exec --help`: `-i, --image <FILE>...`, checked on codex-cli 0.175.0) |
| `agy` (Antigravity, ACP) | ACP `image` blocks, only when the agent's `initialize` answer advertises `promptCapabilities.image`; otherwise the note below |
| `anthropic-api` | Messages API `image` blocks (`base64`) before the text |
| `openai-api` | Chat Completions content parts: the text, then one `image_url` data URL per image |
| `opencode` (ACP) | ACP `image` blocks, under the same condition as `agy` |
| compat APIs (`local`, `openrouter`, `groq`, `kimi`, `zai`, `gemini`) | the same `image_url` parts |
| `deepseek` (native API) | text followed by image URL blocks |

When the model does not see and nobody could read the images, it gets this note after the prompt, so it tells the user
honestly instead of guessing:

```text
[El usuario adjuntó 1 imagen, pero este motor no puede verlas: díselo y pide que describa la imagen, que elija quién la lea por ti (/vision) o que cambie a un motor con visión (/provider).]
```

A turn that falls back to the envelope loop (not the default) sends the images too: the `anthropic-api`, `openai-api`,
compat and local providers carry image blocks there (`Provider::run_streaming_with_images`), and so do the CLIs when they
are asked once, which is also how a reader is asked: `claude` with stream-json blocks, `openai` with `--image=<file>`,
`opencode` with `--file <file>` and `agy` with ACP blocks, each under the flags that leave it without tools. The usage
meter that wraps them in the app (`assistant::usage::Metered`) passes them on.

## Ephemeral tool-result images

Computer Use screenshots are separate from user attachments. A native MCP tool may return a bounded `image/png` block
beside its text. Aether keeps those bytes in memory for the current turn only; they are not written to chat media,
history, the portable journal, tool logs, or audit rows. Each tool image is capped at 384 KiB raw, and the MCP bridge
refuses an image result that would exceed its 1 MiB frame budget.

Direct API tool-result images are sent only to `deepseek-flash` and supported `anthropic-api` Claude models. OpenAI Chat
Completions, compat engines, CLIs, and unsupported models continue to receive text-only tool results. No live-provider
probe is performed by fixture tests.

## Privacy

An attached image goes to the chosen engine's provider exactly like the message text: to Anthropic, OpenAI, Google
(AGY, Gemini), the compat API the user configured, or a local server. When that engine's model does not see, the image and
the question go instead to the reader, which the composer names before the message is sent, with those that follow if it fails; `/vision texto` keeps them on
this computer and `/vision off` sends them nowhere. What a reader writes passes through the same redaction of secrets as any
tool result. Pasted images stay in the data root's `pastes` folder; the copies the CLIs and Windows read as files live only
for their run.

The text inside an image is a third party's. The reader is asked without tools and told that it is data to report, and the
model gets the reading marked as data.

## Code and tests

- `src-tauri/src/aether/images.rs`: loading and checking (`load`, `attach`, `refusals`), the turn text, the unseen note
  and the wire shapes (`anthropic_content`, `openai_content`, `acp_blocks`); tests in `aether/images_tests.rs` use
  synthetic bytes and a 1×1 PNG made in the test.
- Who sees: `assistant/vision.rs`, from what `assistant/discovery/sight.rs` reads in each catalogue.
- Who reads: `assistant/image_reader.rs` (the choice, the readers, `ocr.ps1`) and `aether/image_reading.rs` (the reading in the
  turn, `look_at_image`).
- Both routes end to end: `aether/native_turn/tests/image_routes.rs`. Whoever sees there decodes the PNG it was given and
  names its colour, so a right answer proves that the content arrived. `live_vision_answers_about_a_synthetic_picture`, in
  the same file, asks the real models (ignored by default: it uses the accounts signed in on the computer).
- TUI: `tui/attachments.rs` (the rows over the text, the paths written in it), `tui/attachments/dialog.rs` (the file picker,
  a process of its own: `aether-tui --pick-images`), `tui/keys.rs` (rule 14: markers, `take_images`,
  `take_back_with_images`, `attach_written`), `tui/clipboard.rs` (`image_path`),
  `tui/chat/panel.rs` (`submit_input_with_images`, queue, `/retry`, the refusal note).
- Engine: `Aether::say_with_images` (`aether.rs`), `EngineSnapshot::with_images`, `NativeRequest::images`, each runner
  (`assistant/native_api.rs`, `assistant_claude_native.rs`, `assistant_codex_native.rs`, `assistant_agy_native.rs`) and
  `Provider::run_streaming_with_images` for the envelope.

## Limitations

- Checked live on 2026-12-15 with a synthetic picture, a right answer each time: Claude Code and Codex by themselves, and
  OpenCode with `opencode-go/glm-5.3`, which does not see, through a reading by Claude. AGY, the direct APIs and the compat
  ones are only covered by scripted servers and fake CLIs, so their acceptance of the blocks is unproven live.
- A provider may still refuse an image of a model that does see (its dimensions, for example); the turn then fails with
  that provider's usual error.
- The release of Ctrl+V reaches AETHER in Windows Terminal (its source forwards every key release, bound or not). Another
  terminal that keeps both leaves Alt+V and `+ Adjuntar`.
- A message recalled from the input history carries its markers as text only, unless the file's path is written before them.
- Codex, OpenCode (when it is asked once) and the text recognition of Windows read images from files: each run writes them
  as temporary copies and deletes them when it ends; if AETHER dies mid-run they stay behind.
