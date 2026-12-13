//! Safe, read-only thumbnails of real mission screenshots.

use crate::aether::{dispatch::tools::Mission, edit::handoff::HandoffStore, Aether};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::UNIX_EPOCH,
};

const MAX_PNG_BYTES: usize = 128 * 1024;
const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 8 * 1024 * 1024;
const MAX_PIXELS: u64 = 2_000_000;
const THUMB_WIDTH: usize = 24;
const THUMB_HEIGHT: usize = 12;
const SHADES: &[char] = &['█', '▓', '▒', '░', ' '];

pub(super) const INSTRUCTION: &str = "Si la tarea es visual, guarda una captura PNG real del resultado final renderizado como <mission-id>.preview.png junto al handoff <mission-id>.md. No inventes capturas ni escribas una imagen simulada. No hagas commit de la captura ni ejecutes el resultado automáticamente.";

pub(super) fn visual(task: &str) -> bool {
    let folded = crate::aether::dispatch::router::fold(task);
    if folded.contains("sin disenar")
        || folded.contains("sin interfaz")
        || folded.contains("sin ui")
    {
        return false;
    }
    let has_visual_intent = [
        "visual",
        "diseno",
        "mockup",
        "wireframe",
        "interfaz",
        "pantalla",
        "frontend",
        "ui",
        "preview",
        "render",
    ]
    .iter()
    .any(|word| contains_word(&folded, word));
    let has_visual_subject = [
        "pantalla",
        "interfaz",
        "ui",
        "mockup",
        "wireframe",
        "frontend",
        "web",
        "landing",
        "app",
        "diseno",
    ]
    .iter()
    .any(|word| contains_word(&folded, word));
    has_visual_intent && has_visual_subject
}

fn contains_word(text: &str, word: &str) -> bool {
    text.split(|ch: char| !ch.is_alphanumeric())
        .any(|part| part == word)
}

pub(super) fn render(aether: &Aether, missions: [Option<&Mission>; 2]) -> String {
    let Ok(guard) = aether.handoff_store.lock().map(|store| store.clone()) else {
        return paired_text(&Preview::Unavailable, &Preview::Unavailable, ["A", "B"]);
    };
    let Some(store) = guard.as_ref() else {
        return paired_text(&Preview::Unavailable, &Preview::Unavailable, ["A", "B"]);
    };
    let previews = missions.map(|mission| match mission {
        Some(mission) if !mission.discarded && mission.merged.is_none() => {
            read_preview(store, &mission.request.id, mission.started_ms)
        }
        Some(_) => Preview::Unavailable,
        None => Preview::NoMission,
    });
    let labels = missions.map(|m| m.and_then(|m| m.request.launch.model.as_deref()).unwrap_or("—"));
    paired_text(&previews[0], &previews[1], labels)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Preview {
    Ready(String),
    Missing,
    NoMission,
    Unavailable,
    Stale,
    Unsafe,
    Invalid,
}

fn read_preview(store: &HandoffStore, id: &str, started_ms: u64) -> Preview {
    let Ok(handoff) = store.path_for(id) else {
        return Preview::Unsafe;
    };
    let image = handoff.with_file_name(format!("{id}.preview.png"));
    let handoff_bytes = match safe_read(&handoff, MAX_PNG_BYTES) {
        Ok((bytes, _)) => bytes,
        Err(ReadError::Missing) => return Preview::Missing,
        Err(ReadError::Unsafe) => return Preview::Unsafe,
        Err(ReadError::TooLarge | ReadError::Io) => return Preview::Invalid,
    };
    if handoff_bytes.is_empty() {
        return Preview::Missing;
    }
    let (bytes, modified_ms) = match safe_read(&image, MAX_IMAGE_BYTES) {
        Ok((bytes, modified_ms)) => (bytes, modified_ms),
        Err(ReadError::Missing) => return Preview::Missing,
        Err(ReadError::Unsafe) => return Preview::Unsafe,
        Err(ReadError::TooLarge | ReadError::Io) => return Preview::Invalid,
    };
    if modified_ms < started_ms {
        return Preview::Stale;
    }
    match decode_thumbnail(&bytes) {
        Some(thumbnail) => Preview::Ready(thumbnail),
        None => Preview::Invalid,
    }
}

#[derive(Debug)]
enum ReadError {
    Missing,
    Unsafe,
    TooLarge,
    Io,
}

fn safe_read(path: &Path, max_bytes: usize) -> Result<(Vec<u8>, u64), ReadError> {
    let denied = || ReadError::Unsafe;
    let base_parent = path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(denied)?;
    if !base_parent.is_absolute() {
        return Err(denied());
    }
    let relative = path.strip_prefix(base_parent).map_err(|_| denied())?;
    let mut dir = fs::canonicalize(base_parent).map_err(|_| ReadError::Missing)?;
    #[cfg(windows)]
    let mut guards = Vec::new();
    for component in relative.parent().ok_or_else(denied)?.components() {
        dir.push(component);
        #[cfg(windows)]
        let meta = {
            use std::os::windows::fs::OpenOptionsExt;
            let handle = fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .custom_flags(0x0220_0000)
                .open(&dir)
                .map_err(classify_io)?;
            let meta = handle.metadata().map_err(|_| ReadError::Unsafe)?;
            guards.push(handle);
            meta
        };
        #[cfg(not(windows))]
        let meta = fs::symlink_metadata(&dir).map_err(classify_io)?;
        if !meta.is_dir() || redirected(&meta) {
            return Err(denied());
        }
    }
    let file_path = dir.join(relative.file_name().ok_or_else(denied)?);
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000).share_mode(3);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(&file_path).map_err(classify_io)?;
    let metadata = file.metadata().map_err(|_| ReadError::Unsafe)?;
    if !metadata.is_file() || redirected(&metadata) || !single_link(&file, &metadata) {
        return Err(denied());
    }
    if metadata.len() > max_bytes as u64 {
        return Err(ReadError::TooLarge);
    }
    let modified_ms = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|t| t.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Io)?;
    if bytes.len() > max_bytes {
        return Err(ReadError::TooLarge);
    }
    Ok((bytes, modified_ms))
}

fn classify_io(error: io::Error) -> ReadError {
    if error.kind() == io::ErrorKind::NotFound {
        ReadError::Missing
    } else {
        ReadError::Unsafe
    }
}

#[cfg(windows)]
fn redirected(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn redirected(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[cfg(windows)]
fn single_link(file: &fs::File, _: &fs::Metadata) -> bool {
    use std::{ffi::c_void, mem::MaybeUninit, os::windows::io::AsRawHandle};
    #[repr(C)]
    struct Info {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        volume: u32,
        size_hi: u32,
        size_lo: u32,
        links: u32,
        index_hi: u32,
        index_lo: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut Info) -> i32;
    }
    let mut info = MaybeUninit::<Info>::uninit();
    unsafe {
        GetFileInformationByHandle(file.as_raw_handle().cast(), info.as_mut_ptr()) != 0
            && info.assume_init().links == 1
    }
}
#[cfg(unix)]
fn single_link(_: &fs::File, metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() == 1
}
#[cfg(not(any(unix, windows)))]
fn single_link(_: &fs::File, _: &fs::Metadata) -> bool {
    true
}

fn decode_thumbnail(bytes: &[u8]) -> Option<String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: MAX_DECODED_BYTES,
    });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > 4096
        || info.height > 4096
        || u64::from(info.width) * u64::from(info.height) > MAX_PIXELS
    {
        return None;
    }
    let capacity = reader.output_buffer_size()?;
    if capacity > MAX_DECODED_BYTES {
        return None;
    }
    let mut frame = vec![0; capacity];
    let output = reader.next_frame(&mut frame).ok()?;
    if output.bit_depth != png::BitDepth::Eight {
        return None;
    }
    frame.truncate(output.buffer_size());
    let channels = match output.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let width = output.width as usize;
    let height = output.height as usize;
    let mut out = String::new();
    for ty in 0..THUMB_HEIGHT {
        if ty > 0 {
            out.push('\n');
        }
        let y0 = ty * height / THUMB_HEIGHT;
        let y1 = ((ty + 1) * height / THUMB_HEIGHT).max(y0 + 1).min(height);
        for tx in 0..THUMB_WIDTH {
            let x0 = tx * width / THUMB_WIDTH;
            let x1 = ((tx + 1) * width / THUMB_WIDTH).max(x0 + 1).min(width);
            let mut sum = 0u64;
            let mut count = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * width + x) * channels;
                    let (luma, alpha) = match output.color_type {
                        png::ColorType::Grayscale => (frame[i], 255),
                        png::ColorType::GrayscaleAlpha => (frame[i], frame[i + 1]),
                        png::ColorType::Rgb => {
                            (luminance(frame[i], frame[i + 1], frame[i + 2]), 255)
                        }
                        png::ColorType::Rgba => (
                            luminance(frame[i], frame[i + 1], frame[i + 2]),
                            frame[i + 3],
                        ),
                        png::ColorType::Indexed => return None,
                    };
                    sum +=
                        (u64::from(luma) * u64::from(alpha) + 255 * (255 - u64::from(alpha))) / 255;
                    count += 1;
                }
            }
            let light = (sum / count.max(1)) as usize;
            let shade = (light * (SHADES.len() - 1) / 256).min(SHADES.len() - 1);
            out.push(SHADES[shade]);
        }
    }
    Some(out)
}

fn luminance(r: u8, g: u8, b: u8) -> u8 {
    ((u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000) / 10_000) as u8
}

fn paired_text(a: &Preview, b: &Preview, labels: [&str; 2]) -> String {
    let label = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '—'))
            .take(24)
            .collect()
    };
    let mut out = format!(
        "Vista previa visual · A: {} · B: {}\n",
        label(labels[0]),
        label(labels[1])
    );
    let status = |p: &Preview| match p {
        Preview::Ready(_) => "captura real",
        Preview::Missing => "sin captura",
        Preview::NoMission => "sin misión",
        Preview::Unavailable => "misión no disponible",
        Preview::Stale => "captura anterior al inicio",
        Preview::Unsafe => "archivo no seguro",
        Preview::Invalid => "captura inválida",
    };
    out.push_str(&format!("Estado · A: {} · B: {}\n", status(a), status(b)));
    if !matches!(a, Preview::Ready(_)) && !matches!(b, Preview::Ready(_)) {
        return out;
    }
    out.push_str("```text\n");
    let thumbnails = [a, b].map(|preview| match preview {
        Preview::Ready(text) => Some(text.lines().collect::<Vec<_>>()),
        _ => None,
    });
    for row in 0..THUMB_HEIGHT {
        let side = |index: usize| {
            thumbnails[index]
                .as_ref()
                .and_then(|lines| lines.get(row))
                .copied()
                .unwrap_or(if row == 0 { "(sin captura)" } else { "" })
        };
        out.push_str(&format!("{:<24} │ {}\n", side(0), side(1)));
    }
    out.push_str("```");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aether::edit::handoff::HandoffStore;
    use std::{fs, path::PathBuf};

    #[test]
    fn detects_visual_work_without_matching_unrelated_word_fragments() {
        assert!(visual(
            "quiero hacer un diseño visual de una pantalla de onboarding"
        ));
        assert!(visual("Create a UI mockup and a rendered preview"));
        assert!(!visual(
            "revisa visualmente el código Rust, sin diseñar una interfaz"
        ));
        assert!(!visual("build the visualization data parser"));
    }

    #[test]
    fn handoff_instruction_requests_a_real_named_png_without_auto_execution() {
        assert!(
            INSTRUCTION.contains("<mission-id>.preview.png"),
            "{INSTRUCTION}"
        );
        assert!(INSTRUCTION.contains("captura"), "{INSTRUCTION}");
        assert!(INSTRUCTION.contains("ni ejecutes"), "{INSTRUCTION}");
        assert!(
            INSTRUCTION.to_lowercase().contains("no hagas commit"),
            "{INSTRUCTION}"
        );
    }

    #[test]
    fn a_real_bounded_png_becomes_a_paired_unicode_luminance_thumbnail() {
        let fixture = Fixture::new();
        let store = HandoffStore::new(fixture.root.clone());
        let id = "abc123";
        write_handoff(&store, id);
        let image = fixture_png(2, 1, &[0, 0, 0, 255, 255, 255]);
        write_preview(&store, id, &image);

        let preview = read_preview(&store, id, crate::collector::now_ms().saturating_sub(5_000));
        let Preview::Ready(_) = preview else {
            panic!("real post-launch PNG should be available: {preview:?}")
        };
        let pair = paired_text(&preview, &preview, ["Codex", "Claude Code"]);
        assert!(
            pair.contains("```text\n") && pair.ends_with("```"),
            "{pair}"
        );
        assert!(
            pair.contains("Codex") && pair.contains("Claude Code"),
            "{pair}"
        );
        assert!(
            pair.contains('█'),
            "actual dark pixels should render as dense luminance: {pair}"
        );
        assert!(
            pair.contains('░'),
            "actual light pixels should render as light luminance: {pair}"
        );
        assert!(
            pair.contains('│'),
            "both candidates are aligned on one row: {pair}"
        );
        assert!(
            !pair.contains(&fixture.root.to_string_lossy().to_string()),
            "no filesystem path is exposed"
        );
        assert!(pair.chars().count() <= 4_000, "paired preview is bounded");
    }

    #[test]
    fn stale_or_missing_images_are_named_as_unavailable_not_fabricated() {
        let fixture = Fixture::new();
        let store = HandoffStore::new(fixture.root.clone());
        let id = "abc123";
        write_handoff(&store, id);
        write_preview(&store, id, &fixture_png(1, 1, &[1, 2, 3]));

        let stale = read_preview(
            &store,
            id,
            crate::collector::now_ms().saturating_add(60_000),
        );
        assert_eq!(stale, Preview::Stale);
        let missing = read_preview(&store, "def456", 0);
        assert_eq!(missing, Preview::Missing);
        let pair = paired_text(&stale, &missing, ["A", "B"]);
        assert!(pair.contains("captura anterior"), "{pair}");
        assert!(pair.contains("sin captura"), "{pair}");
        assert!(
            !pair.contains('█'),
            "unavailable previews must never draw invented pixels"
        );
    }

    #[test]
    fn symlinked_previews_and_invalid_mission_ids_are_refused() {
        let fixture = Fixture::new();
        let store = HandoffStore::new(fixture.root.clone());
        let id = "abc123";
        write_handoff(&store, id);
        let outside = fixture.root.join("outside.png");
        fs::write(&outside, fixture_png(1, 1, &[0, 0, 0])).unwrap();
        let preview = preview_path(&store, id);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &preview).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(&outside, &preview).is_err() {
            return;
        }
        assert_eq!(read_preview(&store, id, 0), Preview::Unsafe);
        assert_eq!(read_preview(&store, "../../outside", 0), Preview::Unsafe);
    }

    #[test]
    fn malformed_and_oversized_images_are_not_rendered() {
        let fixture = Fixture::new();
        let store = HandoffStore::new(fixture.root.clone());
        let id = "abc123";
        write_handoff(&store, id);
        write_preview(&store, id, b"not a png");
        assert_eq!(read_preview(&store, id, 0), Preview::Invalid);
    }

    #[test]
    fn paired_view_distinguishes_missing_missions_from_unavailable_storage() {
        let no_mission = paired_text(&Preview::NoMission, &Preview::Missing, ["A", "B"]);
        assert!(no_mission.contains("sin misión") && no_mission.contains("sin captura"));
        let unavailable = paired_text(&Preview::Unavailable, &Preview::Unavailable, ["A", "B"]);
        assert!(unavailable.contains("misión no disponible"));
        assert!(!unavailable.contains('█'));
    }

    fn fixture_png(width: u32, height: u32, bytes: &[u8]) -> Vec<u8> {
        let mut encoded = Vec::new();
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(bytes).unwrap();
        drop(writer);
        encoded
    }

    fn write_handoff(store: &HandoffStore, id: &str) {
        let path = store.path_for(id).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# handoff\n").unwrap();
    }

    fn preview_path(store: &HandoffStore, id: &str) -> PathBuf {
        store
            .path_for(id)
            .unwrap()
            .with_file_name(format!("{id}.preview.png"))
    }

    fn write_preview(store: &HandoffStore, id: &str, bytes: &[u8]) {
        fs::write(preview_path(store, id), bytes).unwrap();
    }

    struct Fixture {
        root: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("aether-preview-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
