//! Images attached to a chat message (aether-documents-and-images S4, docs/aether-images.md).
//!
//! The TUI sends the words with an `[Imagen #N]` marker where each image was and the files' paths apart. A turn loads each
//! file once (`attach`): a regular file, never a link, at most `MAX_IMAGE_BYTES`, at most `MAX_IMAGES` per message, and
//! PNG, JPEG, GIF or WebP by its own first bytes (the name's extension decides nothing). A refused image is never dropped
//! in silence: the turn's text names it and says why, for the model, and the chat says the same to the user
//! (`refusals`, read before the turn starts). Named chats store bounded accepted bytes by user-row ID and path-free markers;
//! unbound requests keep their existing one-turn behavior (`Attached::turn_text`).
//!
//! The wire helpers below are the one shape of each provider family's image blocks; an engine that cannot see images
//! gets `with_unseen_note` instead, so its model tells the user rather than pretending to see them.

use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

/// Most images one message carries; the rest are refused, each said.
pub(crate) const MAX_IMAGES: usize = 5;
/// Most bytes one image may weigh.
pub(crate) const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
/// Most bytes the images of one message may add up to: in base64 (4/3 larger) they stay under the request size the
/// providers accept (Anthropic's is 32 MB), with room for the text.
pub(crate) const MAX_TOTAL_BYTES: u64 = 15 * 1024 * 1024;

/// One attached image, checked: what it is (by its bytes) and its bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct ImageInput {
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for ImageInput {
    // Never the bytes: a failed assertion would print megabytes.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageInput({}, {} bytes)", self.media_type, self.bytes.len())
    }
}

impl ImageInput {
    pub(crate) fn base64(&self) -> String { crate::terminal::base64::encode(&self.bytes) }

    /// The file extension of its media type, for a CLI that takes images as files.
    pub(crate) fn extension(&self) -> &'static str {
        match self.media_type {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            _ => "webp",
        }
    }

    /// `data:<type>;base64,<data>`, the URL form of the OpenAI-style wires.
    pub(crate) fn data_url(&self) -> String { format!("data:{};base64,{}", self.media_type, self.base64()) }
}

/// The media type `head` (a file's first bytes) starts with: PNG, JPEG, GIF or WebP; anything else is `None`.
pub(crate) fn sniff(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") { Some("image/png") }
    else if head.starts_with(&[0xFF, 0xD8, 0xFF]) { Some("image/jpeg") }
    else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") { Some("image/gif") }
    else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" { Some("image/webp") }
    else { None }
}

const NOT_FOUND: &str = "no encontré el archivo";
const LINK: &str = "es un enlace simbólico; adjunta el archivo original";
const NOT_A_FILE: &str = "no es un archivo";
const EMPTY: &str = "el archivo está vacío";
const UNREADABLE: &str = "no pude leer el archivo";
const NOT_AN_IMAGE: &str = "no es una imagen PNG, JPEG, GIF ni WebP";
pub(crate) const TOO_MANY: &str = "un mensaje lleva como máximo 5 imágenes";
pub(crate) const TOO_MUCH: &str = "las imágenes de un mensaje suman como máximo 15 MiB";

/// Why an image of this size is refused.
fn too_big(len: u64) -> String {
    let mib = format!("{:.1}", len as f64 / (1024.0 * 1024.0)).replace('.', ",");
    format!("pesa {mib} MiB y el límite es 5 MiB por imagen")
}

/// The open file at `path` and its size, or why it cannot be an attached image: no file, a link, a folder, empty or too
/// big. Reads nothing of it.
fn open(path: &Path) -> Result<(std::fs::File, u64), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { NOT_FOUND } else { UNREADABLE }.to_owned())?;
    if meta.file_type().is_symlink() { return Err(LINK.to_owned()); }
    if !meta.is_file() { return Err(NOT_A_FILE.to_owned()); }
    let file = std::fs::File::open(path).map_err(|_| UNREADABLE.to_owned())?;
    let len = file.metadata().map_err(|_| UNREADABLE.to_owned())?.len();
    if len == 0 { return Err(EMPTY.to_owned()); }
    if len > MAX_IMAGE_BYTES { return Err(too_big(len)); }
    Ok((file, len))
}

/// The image at `path`, read once and checked by its bytes, or why it is refused (plain Spanish, for the user and the model).
pub(crate) fn load(path: &Path) -> Result<ImageInput, String> {
    let (file, _) = open(path)?;
    let mut bytes = Vec::new();
    // Bounded: a file that grew since `open` is still refused, never read whole.
    file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes).map_err(|_| UNREADABLE.to_owned())?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES { return Err(too_big(bytes.len() as u64)); }
    let media_type = sniff(&bytes).ok_or_else(|| NOT_AN_IMAGE.to_owned())?;
    Ok(ImageInput { media_type, bytes })
}

/// The size of the image at `path`, or why it would be refused, reading only its first bytes: what the composer shows and
/// what the chat tells the user when the message is sent (the turn loads it again, and says the same to the model).
pub(crate) fn check(path: &Path) -> Result<u64, String> {
    let (file, len) = open(path)?;
    let mut head = Vec::with_capacity(16);
    file.take(16).read_to_end(&mut head).map_err(|_| UNREADABLE.to_owned())?;
    sniff(&head).map(|_| len).ok_or_else(|| NOT_AN_IMAGE.to_owned())
}

/// The images of a message are taken in order while they fit: the count and the bytes already taken decide whether one
/// more goes. `Ok(bytes)` for an image that goes, adding them to `total`.
fn admit(i: usize, total: &mut u64, taken: &mut usize, size: Result<u64, String>) -> Result<u64, String> {
    if *taken >= MAX_IMAGES || i >= MAX_IMAGES { return Err(TOO_MANY.to_owned()); }
    let size = size?;
    if *total + size > MAX_TOTAL_BYTES { return Err(TOO_MUCH.to_owned()); }
    *total += size;
    *taken += 1;
    Ok(size)
}

/// What the chat tells the user about the images of a message it sends: one sentence per refused image, in order.
pub(crate) fn refusals(paths: &[String]) -> Vec<String> {
    let (mut total, mut taken) = (0, 0);
    paths.iter().enumerate().filter_map(|(i, path)| {
        let size = if i >= MAX_IMAGES { Err(TOO_MANY.to_owned()) } else { check(Path::new(path)) };
        admit(i, &mut total, &mut taken, size).err().map(|why| format!("No adjunté la imagen #{}: {why}.", i + 1))
    }).collect()
}

/// The images of one turn: the ones that go to the model, and one line per attached file for the turn's text.
#[derive(Debug, Default)]
pub(crate) struct Attached {
    pub images: Vec<ImageInput>,
    /// Original positions, including gaps when an earlier selection failed.
    pub ordinals: Vec<usize>,
    /// `[Imagen #N]: <path>`, with why when it was refused, one per file, in order.
    lines: Vec<String>,
    /// Path-free text for the durable conversation row.
    history_lines: Vec<String>,
}

impl Attached {
    pub(crate) fn is_empty(&self) -> bool { self.lines.is_empty() }

    /// The user's words with the attached files under them: the ephemeral model text for an unbound request.
    pub(crate) fn turn_text(&self, words: &str) -> String {
        if self.lines.is_empty() { return words.to_owned(); }
        format!("{words}\n\n{}", self.lines.join("\n"))
    }

    /// Durable transcript text never keeps a local path, while preserving which images were accepted or refused.
    pub(crate) fn history_text(&self, words: &str) -> String {
        if self.history_lines.is_empty() { return words.to_owned(); }
        format!("{words}\n\n{}", self.history_lines.join("\n"))
    }
}

/// Loads the files of a message, in the order of its `[Imagen #N]` markers.
pub(crate) fn attach(paths: &[String]) -> Attached {
    let mut attached = Attached::default();
    let (mut total, mut taken) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        let n = i + 1;
        let loaded = if i >= MAX_IMAGES { Err(TOO_MANY.to_owned()) } else { load(Path::new(path)) };
        let loaded = loaded.and_then(|image| admit(i, &mut total, &mut taken, Ok(image.bytes.len() as u64)).map(|_| image));
        match loaded {
            Ok(image) => {
                attached.images.push(image);
                attached.ordinals.push(i);
                attached.lines.push(format!("[Imagen #{n}]: {path}"));
                attached.history_lines.push(format!("[Imagen #{n}]: adjunta"));
            }
            Err(why) => { attached.history_lines.push(format!("[Imagen #{n}]: no se adjuntó: {why}")); attached.lines.push(format!("[Imagen #{n}]: {path} (no se adjuntó: {why})")); }
        }
    }
    attached
}

/// What an engine that cannot see images reads after the prompt, so its model tells the user honestly.
pub(crate) fn unseen_note(count: usize) -> String {
    let what = if count == 1 { "1 imagen".to_owned() } else { format!("{count} imágenes") };
    format!("[El usuario adjuntó {what}, pero este motor no puede verlas: díselo y pide que describa la imagen, que elija quién la lea por ti (/vision) o que cambie a un motor con visión (/provider).]")
}

/// `prompt` with `unseen_note` under it; `prompt` itself when there is no image.
pub(crate) fn with_unseen_note(prompt: &str, count: usize) -> String {
    if count == 0 { prompt.to_owned() } else { format!("{prompt}\n\n{}", unseen_note(count)) }
}

/// Anthropic's content blocks (Messages API, Claude Code's stream-json): the images first, then the text.
pub(crate) fn anthropic_blocks(text: &str, images: &[ImageInput]) -> Vec<Value> {
    let mut blocks: Vec<Value> = images.iter()
        .map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i.media_type, "data": i.base64()}}))
        .collect();
    blocks.push(json!({"type": "text", "text": text}));
    blocks
}

/// A user message's `content` on the Anthropic wire: the plain string with no image (the request as it always was).
pub(crate) fn anthropic_content(text: &str, images: &[ImageInput]) -> Value {
    if images.is_empty() { json!(text) } else { Value::Array(anthropic_blocks(text, images)) }
}

/// A user message's `content` on the OpenAI Chat Completions wire (and every compatible one): the plain string with no
/// image, else the text then one `image_url` part per image, as a data URL.
pub(crate) fn openai_content(text: &str, images: &[ImageInput]) -> Value {
    if images.is_empty() { return json!(text); }
    let mut parts = vec![json!({"type": "text", "text": text})];
    parts.extend(images.iter().map(|i| json!({"type": "image_url", "image_url": {"url": i.data_url()}})));
    Value::Array(parts)
}

/// The code of `not_taken`.
pub(crate) const NOT_TAKEN: &str = "no_images";

/// A provider that found out, once started, that it cannot carry images: nothing was asked yet.
pub(crate) fn not_taken(who: &str) -> crate::assistant::AssistantError {
    crate::assistant::AssistantError::new(NOT_TAKEN, format!("{who} no acepta imágenes en este equipo"))
}

/// Whether an ACP agent's `initialize` answer says its prompts take image blocks (`agentCapabilities.promptCapabilities.image`).
pub(crate) fn acp_takes_images(init: &Value) -> bool {
    let result = &init["result"];
    [&result["agentCapabilities"]["promptCapabilities"]["image"], &result["promptCapabilities"]["image"]].iter().any(|v| v.as_bool() == Some(true))
}

/// An ACP `session/prompt`'s blocks: the images first, then the text.
pub(crate) fn acp_blocks(text: &str, images: &[ImageInput]) -> Vec<Value> {
    let mut blocks: Vec<Value> = images.iter().map(|i| json!({"type": "image", "mimeType": i.media_type, "data": i.base64()})).collect();
    blocks.push(json!({"type": "text", "text": text}));
    blocks
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
