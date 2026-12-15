use super::*;
use std::path::PathBuf;

/// A folder of synthetic files, removed on drop.
struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("aether-images-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }
}
impl Drop for Folder {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// A real 1×1 PNG, made here.
fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&[255, 0, 0, 255]).unwrap();
    out
}

const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F', 0];
const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;";
const WEBP: &[u8] = b"RIFF\x1a\x00\x00\x00WEBPVP8L\x0d\x00\x00\x00";
const BMP: &[u8] = b"BM\x3a\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00";

#[test]
fn the_loader_takes_png_jpeg_gif_and_webp_by_their_bytes_whatever_the_name() {
    let dir = Folder::new();
    let png = tiny_png();
    for (name, bytes, media_type) in [("a.png", &png[..], "image/png"), ("b.jpg", JPEG, "image/jpeg"), ("c.gif", GIF, "image/gif"), ("d.webp", WEBP, "image/webp"), ("captura.bin", &png[..], "image/png")] {
        let image = load(Path::new(&dir.file(name, bytes))).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!((image.media_type, image.bytes.as_slice()), (media_type, bytes), "{name}");
    }
}

#[test]
fn the_loader_refuses_other_bytes_empty_missing_and_oversized_files_saying_why_in_spanish() {
    let dir = Folder::new();
    assert_eq!(load(Path::new(&dir.file("falsa.png", BMP))).unwrap_err(), "no es una imagen PNG, JPEG, GIF ni WebP", "the extension decides nothing");
    assert_eq!(load(Path::new(&dir.file("vacia.png", b""))).unwrap_err(), "el archivo está vacío");
    assert_eq!(load(&dir.0.join("no-existe.png")).unwrap_err(), "no encontré el archivo");
    assert_eq!(load(&dir.0).unwrap_err(), "no es un archivo");
    let mut big = tiny_png();
    big.resize(MAX_IMAGE_BYTES as usize + 1, 0);
    assert_eq!(load(Path::new(&dir.file("grande.png", &big))).unwrap_err(), "pesa 5,0 MiB y el límite es 5 MiB por imagen");
    big.truncate(MAX_IMAGE_BYTES as usize);
    assert!(load(Path::new(&dir.file("justa.png", &big))).is_ok(), "exactly 5 MiB is taken");
}

#[test]
fn the_loader_refuses_a_symbolic_link_to_an_image() {
    let dir = Folder::new();
    let target = dir.file("real.png", &tiny_png());
    let link = dir.0.join("enlace.png");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&target, &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&target, &link);
    // Windows lets only an administrator or developer mode make one: nothing to check without it.
    if made.is_err() { return; }
    assert_eq!(load(&link).unwrap_err(), "es un enlace simbólico; adjunta el archivo original");
    assert_eq!(refusals(&[link.to_string_lossy().into_owned()]), ["No adjunté la imagen #1: es un enlace simbólico; adjunta el archivo original."]);
}

#[test]
fn a_message_carries_five_images_and_the_turn_text_names_every_file_and_each_refusal() {
    let dir = Folder::new();
    let png = tiny_png();
    let mut paths: Vec<String> = (1..=6).map(|i| dir.file(&format!("i{i}.png"), &png)).collect();
    paths[1] = dir.file("doc.png", BMP);
    let attached = attach(&paths);
    assert_eq!(attached.images.len(), 4, "the second is no image and the sixth is one too many");
    let text = attached.turn_text("compara [Imagen #1] y [Imagen #3]");
    let durable = attached.history_text("compara [Imagen #1] y [Imagen #3]");
    assert!(durable.contains("[Imagen #1]: adjunta") && durable.contains("no se adjuntó"));
    assert!(paths.iter().all(|path| !durable.contains(path)), "durable image markers must not retain source paths");
    let expected = format!(
        "compara [Imagen #1] y [Imagen #3]\n\n[Imagen #1]: {}\n[Imagen #2]: {} (no se adjuntó: no es una imagen PNG, JPEG, GIF ni WebP)\n[Imagen #3]: {}\n[Imagen #4]: {}\n[Imagen #5]: {}\n[Imagen #6]: {} (no se adjuntó: un mensaje lleva como máximo 5 imágenes)",
        paths[0], paths[1], paths[2], paths[3], paths[4], paths[5]
    );
    assert_eq!(text, expected);
    assert_eq!(refusals(&paths), [
        "No adjunté la imagen #2: no es una imagen PNG, JPEG, GIF ni WebP.".to_owned(),
        "No adjunté la imagen #6: un mensaje lleva como máximo 5 imágenes.".to_owned(),
    ]);
    let none = attach(&[]);
    assert!(none.is_empty() && none.turn_text("hola") == "hola", "no image: the words exactly");
}

#[test]
fn the_wire_helpers_keep_the_plain_string_without_images_and_shape_each_family() {
    let image = ImageInput { media_type: "image/png", bytes: vec![1, 2, 3] };
    assert_eq!(anthropic_content("hola", &[]), json!("hola"));
    assert_eq!(openai_content("hola", &[]), json!("hola"));
    assert_eq!(anthropic_content("hola", std::slice::from_ref(&image)), json!([
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AQID"}},
        {"type": "text", "text": "hola"},
    ]));
    assert_eq!(openai_content("hola", std::slice::from_ref(&image)), json!([
        {"type": "text", "text": "hola"},
        {"type": "image_url", "image_url": {"url": "data:image/png;base64,AQID"}},
    ]));
    assert_eq!(acp_blocks("hola", std::slice::from_ref(&image)), [json!({"type": "image", "mimeType": "image/png", "data": "AQID"}), json!({"type": "text", "text": "hola"})]);
    assert_eq!(with_unseen_note("P", 0), "P");
    assert_eq!(with_unseen_note("P", 1), "P\n\n[El usuario adjuntó 1 imagen, pero este motor no puede verlas: díselo y pide que describa la imagen, que elija quién la lea por ti (/vision) o que cambie a un motor con visión (/provider).]");
    assert!(unseen_note(2).contains("adjuntó 2 imágenes"));
}

#[test]
fn the_images_of_one_message_add_up_to_at_most_the_total_limit_and_the_one_past_it_is_refused_and_said() {
    let dir = Folder::new();
    // Four valid PNG-headed files of 4 MiB: three fit in 15 MiB, the fourth would pass it.
    let mut big = tiny_png();
    big.resize(4 * 1024 * 1024, 0);
    let paths: Vec<String> = (1..=4).map(|i| dir.file(&format!("big{i}.png"), &big)).collect();
    let attached = attach(&paths);
    assert_eq!(attached.images.len(), 3);
    assert!(attached.turn_text("x").ends_with(&format!("[Imagen #4]: {} (no se adjuntó: las imágenes de un mensaje suman como máximo 15 MiB)", paths[3])), "{}", attached.turn_text("x"));
    assert_eq!(refusals(&paths), ["No adjunté la imagen #4: las imágenes de un mensaje suman como máximo 15 MiB.".to_owned()]);
}
