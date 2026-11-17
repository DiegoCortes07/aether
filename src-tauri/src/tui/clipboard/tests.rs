use super::dib::{self, Refused, MAX_SIDE};
use super::*;

/// A packed DIB: a header of `size` bytes (zeroed but for the fields below), then `extra` (masks, a colour table) and
/// the rows as stored.
fn packed(size: u32, width: i32, height: i32, bits: u16, compression: u32, extra: &[u8], rows: &[&[u8]]) -> Vec<u8> {
    let mut dib = vec![0u8; size as usize];
    dib[0..4].copy_from_slice(&size.to_le_bytes());
    dib[4..8].copy_from_slice(&width.to_le_bytes());
    dib[8..12].copy_from_slice(&height.to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&bits.to_le_bytes());
    dib[16..20].copy_from_slice(&compression.to_le_bytes());
    dib.extend_from_slice(extra);
    for row in rows {
        dib.extend_from_slice(row);
    }
    dib
}

fn masks(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|m| m.to_le_bytes()).collect()
}

/// The 2×2 picture every layout stores: red, green on top; blue, white below.
const PICTURE: [u8; 16] = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
/// Its rows as 24-bit BGR, each padded from 6 to 8 bytes.
const TOP_24: [u8; 8] = [0, 0, 255, 0, 255, 0, 0, 0];
const BOTTOM_24: [u8; 8] = [255, 0, 0, 255, 255, 255, 0, 0];
/// Its rows as 32-bit BGRA with the fourth byte left 0, as most programs leave it.
const TOP_32: [u8; 8] = [0, 0, 255, 0, 0, 255, 0, 0];
const BOTTOM_32: [u8; 8] = [255, 0, 0, 0, 255, 255, 255, 0];

fn decoded(dib: &[u8]) -> (u32, u32, Vec<u8>) {
    let image = dib::decode(dib).expect("a supported layout");
    (image.width, image.height, image.pixels)
}

#[test]
fn a_24_bit_dib_reads_the_same_pixels_bottom_up_and_top_down() {
    assert_eq!(decoded(&packed(40, 2, 2, 24, 0, &[], &[&BOTTOM_24, &TOP_24])), (2, 2, PICTURE.to_vec()), "a positive height stores the bottom row first");
    assert_eq!(decoded(&packed(40, 2, -2, 24, 0, &[], &[&TOP_24, &BOTTOM_24])), (2, 2, PICTURE.to_vec()), "a negative height is top-down");
    // A colour table (biClrUsed) sits between the header and the pixels, even at 24 bits.
    let mut with_table = packed(40, 2, 2, 24, 0, &[9; 8], &[&BOTTOM_24, &TOP_24]);
    with_table[32..36].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(decoded(&with_table), (2, 2, PICTURE.to_vec()));
}

#[test]
fn a_32_bit_bi_rgb_dib_is_opaque_when_its_alpha_byte_is_unused_and_keeps_a_real_alpha() {
    assert_eq!(decoded(&packed(40, 2, 2, 32, 0, &[], &[&BOTTOM_32, &TOP_32])), (2, 2, PICTURE.to_vec()));
    assert_eq!(decoded(&packed(124, 2, -2, 32, 0, &[], &[&TOP_32, &BOTTOM_32])), (2, 2, PICTURE.to_vec()), "a V5 header, top-down");
    let mut top = TOP_32;
    top[3] = 128;
    let (_, _, pixels) = decoded(&packed(40, 2, -2, 32, 0, &[], &[&top, &BOTTOM_32]));
    assert_eq!(&pixels[..8], &[255, 0, 0, 128, 0, 255, 0, 0], "an alpha that is used is kept, zeros included");
}

#[test]
fn a_32_bit_bitfields_dib_follows_its_masks_after_a_40_byte_header_or_inside_a_v5_one() {
    // Masks after a 40-byte header, in the usual order: no alpha mask, so the picture is opaque.
    let usual = masks(&[0x00FF_0000, 0x0000_FF00, 0x0000_00FF]);
    assert_eq!(decoded(&packed(40, 2, 2, 32, 3, &usual, &[&BOTTOM_32, &TOP_32])), (2, 2, PICTURE.to_vec()));
    // Swapped masks: the bytes are R, G, B, X now, and the result is the same picture.
    let swapped = masks(&[0x0000_00FF, 0x0000_FF00, 0x00FF_0000]);
    let rgbx = |row: &[u8; 8]| [row[2], row[1], row[0], 0, row[6], row[5], row[4], 0];
    assert_eq!(decoded(&packed(40, 2, 2, 32, 3, &swapped, &[&rgbx(&BOTTOM_32), &rgbx(&TOP_32)])), (2, 2, PICTURE.to_vec()));
    // A V5 header carries the masks, alpha included, and no masks follow it.
    let mut v5 = packed(124, 2, 2, 32, 3, &[], &[&[255, 0, 0, 255, 255, 255, 255, 255], &[0, 0, 255, 64, 0, 255, 0, 255]]);
    v5[40..56].copy_from_slice(&masks(&[0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000]));
    let (_, _, pixels) = decoded(&v5);
    assert_eq!(pixels, [255, 0, 0, 64, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]);
}

#[test]
fn other_formats_and_truncated_or_huge_images_are_refused() {
    let refused = |dib: &[u8]| dib::decode(dib).err();
    assert_eq!(refused(&packed(40, 2, 2, 8, 0, &[0; 1024], &[&[0; 4], &[0; 4]])), Some(Refused::Format), "a paletted image");
    assert_eq!(refused(&packed(40, 2, 2, 16, 3, &masks(&[0xF800, 0x07E0, 0x001F]), &[&[0; 4], &[0; 4]])), Some(Refused::Format), "16-bit");
    assert_eq!(refused(&packed(40, 2, 2, 24, 1, &[], &[&BOTTOM_24, &TOP_24])), Some(Refused::Format), "RLE");
    assert_eq!(refused(&packed(40, 2, 2, 0, 5, &[], &[&[0; 16]])), Some(Refused::Format), "an embedded PNG");
    assert_eq!(refused(&packed(40, 2, 2, 24, 3, &masks(&[1, 2, 3]), &[&BOTTOM_24, &TOP_24])), Some(Refused::Format), "bitfields at 24 bits");
    assert_eq!(refused(&packed(40, 2, 2, 24, 0, &[], &[&BOTTOM_24])), Some(Refused::Format), "a row missing");
    assert_eq!(refused(&packed(40, 0, 2, 24, 0, &[], &[])), Some(Refused::Format), "no width");
    assert_eq!(refused(&packed(40, 2, 0, 24, 0, &[], &[])), Some(Refused::Format), "no height");
    assert_eq!(refused(&[12, 0, 0, 0, 2, 0, 2, 0, 1, 0, 24, 0]), Some(Refused::Format), "an OS/2 core header");
    assert_eq!(refused(&[]), Some(Refused::Format));
    // Too big, before anything past the header is read.
    let side = i32::try_from(MAX_SIDE).unwrap() + 1;
    assert_eq!(refused(&packed(40, side, 1, 24, 0, &[], &[])), Some(Refused::TooBig));
    assert_eq!(refused(&packed(40, 4000, -4000, 32, 0, &[], &[])), Some(Refused::TooBig), "64 MB of RGBA is over the 50 MB bound");
}

#[test]
fn a_dib_becomes_a_png_with_exactly_its_pixels() {
    let png = dib::png(&packed(40, 2, 2, 24, 0, &[], &[&BOTTOM_24, &TOP_24])).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height, info.color_type, info.bit_depth), (2, 2, png::ColorType::Rgba, png::BitDepth::Eight));
    assert_eq!(pixels, PICTURE);
    assert_eq!(dib::png(&packed(40, 2, 2, 8, 0, &[], &[])), Err(Refused::Format));
}

/// A folder of its own under the test temp, removed with the value.
struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn scratch() -> Scratch {
    Scratch(std::env::temp_dir().join(format!("aether-tui-pastes-{}", uuid::Uuid::new_v4())))
}

#[test]
fn the_image_on_the_clipboard_is_saved_as_a_new_png_under_the_pastes_folder_of_the_data_root() {
    let root = scratch();
    set_pastes_root(Some(root.0.clone()));
    set("texto").unwrap();
    assert_eq!(save_image(), Ok(None), "text only: no image to save");
    set_image(packed(40, 2, 2, 24, 0, &[], &[&BOTTOM_24, &TOP_24]));
    let first = save_image().unwrap().unwrap();
    let second = save_image().unwrap().unwrap();
    assert!(first.is_absolute() && first.parent() == Some(root.0.join(PASTES).as_path()), "{first:?}");
    assert_ne!(first, second, "a second paste never overwrites the first");
    for path in [&first, &second] {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("paste-") && name.ends_with(".png"), "{name}");
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap())).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, PICTURE);
    }
    // A refused image writes nothing.
    set_image(packed(40, 2, 2, 8, 0, &[], &[]));
    assert_eq!(save_image(), Err(ImageError::Format));
    assert_eq!(std::fs::read_dir(root.0.join(PASTES)).unwrap().count(), 2);
    // Without a data root nothing is written anywhere.
    set_pastes_root(None);
    set_image(packed(40, 2, 2, 24, 0, &[], &[&BOTTOM_24, &TOP_24]));
    assert_eq!(save_image(), Err(ImageError::Save));
}

#[test]
fn the_file_name_takes_the_next_free_number_and_the_folder_is_created() {
    let root = scratch();
    let dir = root.0.join(PASTES);
    let first = save_png(&dir, b"uno", 42).unwrap();
    let second = save_png(&dir, b"dos", 42).unwrap();
    assert_eq!((first.file_name().unwrap(), second.file_name().unwrap()), (std::ffi::OsStr::new("paste-42-1.png"), std::ffi::OsStr::new("paste-42-2.png")));
    assert_eq!(std::fs::read(&first).unwrap(), b"uno", "the first file is left as it was");
}

// ---------- terminal-manager S4: OSC 52 where there is no native clipboard ----------

#[test]
fn an_osc_52_copy_is_the_exact_escape_sequence_and_a_text_over_the_bound_is_refused() {
    assert_eq!(osc52("hola").unwrap(), b"\x1b]52;c;aG9sYQ==\x07");
    assert_eq!(osc52("ñ\n").unwrap(), b"\x1b]52;c;w7EK\x07", "UTF-8 bytes, a line break included");
    assert_eq!(osc52("").unwrap(), b"\x1b]52;c;\x07");
    let at_bound = "x".repeat(OSC52_LIMIT);
    assert_eq!(osc52(&at_bound).unwrap().len(), 7 + 100_000 + 1, "the bound itself goes: its base64 is 100 000 bytes");
    let error = osc52(&format!("{at_bound}x")).unwrap_err();
    assert_eq!((error.kind(), error.to_string()), (io::ErrorKind::InvalidInput, OSC52_TOO_LONG.to_owned()), "one byte over is refused, not cut");
    // The bound is in bytes: 37 500 two-byte characters fill it.
    assert!(osc52(&"ñ".repeat(OSC52_LIMIT / 2)).is_ok() && osc52(&"ñ".repeat(OSC52_LIMIT / 2 + 1)).is_err());
}

// ---------- terminal-manager S5: the last code block of a reply ----------

#[test]
fn the_last_code_block_is_its_content_without_fences_or_language() {
    let reply = "Primero:\n```rust\nfn uno() {}\n```\nY luego:\n```\nlet dos = 2;\n  sangrado\n```\nfin";
    assert_eq!(last_code_block(reply).as_deref(), Some("let dos = 2;\n  sangrado"), "the last one, its own indent kept");
    assert_eq!(last_code_block("```sh\nls -la\n```").as_deref(), Some("ls -la"));
    // A fence inside a list: the content loses the indent the fence had, no more.
    assert_eq!(last_code_block("1. Ejecuta:\n   ```\n   cargo test\n     --lib\n   ```").as_deref(), Some("cargo test\n  --lib"));
    // A fence with a language inside a block is content; only backticks alone close it.
    assert_eq!(last_code_block("````\n```rust\n````").as_deref(), Some("```rust"));
    // A fence left open runs to the end, as Markdown draws it; a blank block is passed over.
    assert_eq!(last_code_block("```\nabierto\nsigue").as_deref(), Some("abierto\nsigue"));
    assert_eq!(last_code_block("```\nbueno\n```\n```\n   \n```").as_deref(), Some("bueno"));
    assert_eq!(last_code_block("sin código, solo `inline`"), None);
    assert_eq!(last_code_block("```\n```"), None);
}

#[test]
fn setting_text_empties_the_image_slot_as_the_real_clipboard_does() {
    set_image(packed(40, 2, 2, 24, 0, &[], &[&BOTTOM_24, &TOP_24]));
    set("otro").unwrap();
    assert_eq!((get().unwrap().as_deref(), image().unwrap()), (Some("otro"), None));
}
