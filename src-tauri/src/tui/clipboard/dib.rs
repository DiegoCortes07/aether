//! An image on the clipboard as a PNG (terminal-manager S3). Windows hands a copied image over as a packed
//! device-independent bitmap (`CF_DIBV5` or `CF_DIB`): a `BITMAPINFOHEADER` (or a V2–V5 header), the colour masks when
//! the header does not carry them, an optional colour table and the rows of pixels. This reads the uncompressed 24- and
//! 32-bit forms (`BI_RGB`, and `BI_BITFIELDS` at 32 bits), bottom-up (a positive height) or top-down (a negative one),
//! into RGBA, and encodes that as a PNG. Every other form is refused, as is an image larger than `MAX_RAW` bytes of RGBA
//! or `MAX_SIDE` pixels on a side; nothing here touches the clipboard, so the tests feed it bytes.

/// Most bytes the RGBA pixels of a pasted image may take (50 MiB, a 4K screenshot is about 33 MB).
pub(crate) const MAX_RAW: u64 = 50 * 1024 * 1024;
/// Most pixels on either side of a pasted image.
pub(crate) const MAX_SIDE: u32 = 32_768;

const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
/// A 32-bit `BI_RGB` pixel is `0xAARRGGBB` in memory order B, G, R, A.
const RGB32: [u32; 4] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000];
/// Entries of a colour table a 24- or 32-bit image may carry (it only ever helps a palette display); more is no bitmap.
const MAX_COLOURS: usize = 256;

/// Why a DIB is not pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Compressed, paletted, 16-bit, truncated or not a DIB at all.
    Format,
    /// Larger than `MAX_RAW` or `MAX_SIDE`.
    TooBig,
}

/// An image as rows of RGBA bytes, top row first.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rgba {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Refused> {
    bytes.get(at..at + 2).and_then(|b| b.try_into().ok()).map(u16::from_le_bytes).ok_or(Refused::Format)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Refused> {
    bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes).ok_or(Refused::Format)
}

/// One channel of a pixel through its mask, scaled to 8 bits (a 10-bit channel too); a channel without a mask reads 0.
fn channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = u64::from(mask >> shift);
    let value = u64::from((pixel & mask) >> shift);
    if max == 255 { value as u8 } else { ((value * 255 + max / 2) / max) as u8 }
}

/// The pixels of a packed DIB as RGBA. A 32-bit image whose alpha is 0 everywhere is opaque: `BI_RGB` leaves that byte
/// unused, and most programs leave it 0, so reading it would paste a fully transparent picture.
pub(crate) fn decode(dib: &[u8]) -> Result<Rgba, Refused> {
    let header = u32_at(dib, 0)? as usize;
    if !matches!(header, 40 | 52 | 56 | 108 | 124) || dib.len() < header {
        return Err(Refused::Format);
    }
    let width = u32_at(dib, 4)? as i32;
    let height = u32_at(dib, 8)? as i32;
    let bits = u16_at(dib, 14)?;
    let compression = u32_at(dib, 16)?;
    let colours = u32_at(dib, 32)? as usize;
    if width <= 0 || height == 0 {
        return Err(Refused::Format);
    }
    let (w, h) = (width.unsigned_abs(), height.unsigned_abs());
    if w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) * 4 > MAX_RAW {
        return Err(Refused::TooBig);
    }
    // The masks: fixed for `BI_RGB`, after a 40-byte header for `BI_BITFIELDS`, inside a V2–V5 header otherwise (the
    // alpha mask from V3 on).
    let (masks, after) = match (compression, bits) {
        (BI_RGB, 24) => (None, header),
        (BI_RGB, 32) => (Some(RGB32), header),
        (BI_BITFIELDS, 32) if header == 40 => (Some([u32_at(dib, 40)?, u32_at(dib, 44)?, u32_at(dib, 48)?, 0]), 52),
        (BI_BITFIELDS, 32) => (Some([u32_at(dib, 40)?, u32_at(dib, 44)?, u32_at(dib, 48)?, if header >= 56 { u32_at(dib, 52)? } else { 0 }]), header),
        _ => return Err(Refused::Format),
    };
    if colours > MAX_COLOURS {
        return Err(Refused::Format);
    }
    let (w, h) = (w as usize, h as usize);
    // Every row is padded to a multiple of 4 bytes.
    let stride = (w * usize::from(bits)).div_ceil(32) * 4;
    let start = after + colours * 4;
    let data = stride.checked_mul(h).and_then(|size| dib.get(start..start.checked_add(size)?)).ok_or(Refused::Format)?;
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        // A positive height stores the bottom row first.
        let row = if height > 0 { h - 1 - y } else { y };
        let row = &data[row * stride..row * stride + stride];
        for x in 0..w {
            match masks {
                None => {
                    let [b, g, r] = [row[x * 3], row[x * 3 + 1], row[x * 3 + 2]];
                    pixels.extend_from_slice(&[r, g, b, 255]);
                }
                Some([red, green, blue, alpha]) => {
                    let pixel = u32::from_le_bytes([row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]]);
                    let a = if alpha == 0 { 255 } else { channel(pixel, alpha) };
                    pixels.extend_from_slice(&[channel(pixel, red), channel(pixel, green), channel(pixel, blue), a]);
                }
            }
        }
    }
    if pixels.chunks_exact(4).all(|p| p[3] == 0) {
        pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Ok(Rgba { width: w as u32, height: h as u32, pixels })
}

/// A packed DIB as the bytes of an RGBA PNG.
pub(crate) fn png(dib: &[u8]) -> Result<Vec<u8>, Refused> {
    let image = decode(dib)?;
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Writing into memory cannot fail but for a size mismatch, which `decode` rules out.
        let mut writer = encoder.write_header().map_err(|_| Refused::Format)?;
        writer.write_image_data(&image.pixels).map_err(|_| Refused::Format)?;
        writer.finish().map_err(|_| Refused::Format)?;
    }
    Ok(out)
}
