//! Audio in memory: the WAV a phrase travels in between the Windows host, Whisper and the natural voice, and the base64
//! it crosses the host's text pipe in. Nothing here touches a file: the user's audio is never stored (S7).

/// The format Whisper reads: 16 kHz, mono, 16-bit.
pub(crate) const WHISPER_RATE: u32 = 16_000;

/// 16-bit PCM samples and their layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pcm {
    pub(crate) rate: u32,
    pub(crate) channels: u16,
    pub(crate) samples: Vec<i16>,
}

impl Pcm {
    /// How long it plays, in milliseconds.
    #[cfg(test)]
    pub(crate) fn duration_ms(&self) -> u64 {
        let frames = self.samples.len() as u64 / u64::from(self.channels.max(1));
        frames * 1000 / u64::from(self.rate.max(1))
    }
}

/// A RIFF/WAVE file of 16-bit PCM.
pub(crate) fn encode(pcm: &Pcm) -> Vec<u8> {
    let data = pcm.samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data);
    let block = pcm.channels * 2;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&u32::try_from(36 + data).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&pcm.channels.to_le_bytes());
    out.extend_from_slice(&pcm.rate.to_le_bytes());
    out.extend_from_slice(&(pcm.rate * u32::from(block)).to_le_bytes());
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&u32::try_from(data).unwrap_or(u32::MAX).to_le_bytes());
    for s in &pcm.samples { out.extend_from_slice(&s.to_le_bytes()); }
    out
}

/// The PCM of a WAV file of 16-bit samples; the error names what is wrong with it.
pub(crate) fn decode(bytes: &[u8]) -> Result<Pcm, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" { return Err("no es un WAV".into()); }
    let (mut at, mut format, mut data) = (12, None, None);
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        match id {
            b"fmt " if body.len() >= 16 => {
                let kind = u16::from_le_bytes([body[0], body[1]]);
                let channels = u16::from_le_bytes([body[2], body[3]]);
                let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                let bits = u16::from_le_bytes([body[14], body[15]]);
                // 0xFFFE (extensible) carries plain PCM in Windows' own captures.
                if !matches!(kind, 1 | 0xFFFE) || bits != 16 { return Err(format!("formato {kind} de {bits} bits no admitido")); }
                format = Some((channels, rate));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    let ((channels, rate), data) = format.zip(data).ok_or("WAV sin formato o sin datos")?;
    let samples = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    Ok(Pcm { rate, channels: channels.max(1), samples })
}

/// `pcm` as Whisper reads it: mono (channels averaged) at 16 kHz (linear interpolation).
pub(crate) fn for_whisper(pcm: &Pcm) -> Pcm {
    let channels = usize::from(pcm.channels.max(1));
    let mono: Vec<i16> = pcm.samples.chunks(channels)
        .map(|frame| (frame.iter().map(|&s| i32::from(s)).sum::<i32>() / frame.len() as i32) as i16)
        .collect();
    if pcm.rate == WHISPER_RATE || mono.is_empty() { return Pcm { rate: WHISPER_RATE, channels: 1, samples: mono }; }
    let out_len = (mono.len() as u64 * u64::from(WHISPER_RATE) / u64::from(pcm.rate)) as usize;
    let step = f64::from(pcm.rate) / f64::from(WHISPER_RATE);
    let samples = (0..out_len).map(|i| {
        let pos = i as f64 * step;
        let (lo, frac) = (pos.floor() as usize, pos.fract());
        let a = f64::from(mono[lo.min(mono.len() - 1)]);
        let b = f64::from(mono[(lo + 1).min(mono.len() - 1)]);
        (a + (b - a) * frac).round() as i16
    }).collect();
    Pcm { rate: WHISPER_RATE, channels: 1, samples }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() { out.push(ALPHABET[(n >> (18 - 6 * i)) as usize & 63] as char); } else { out.push('='); }
        }
    }
    out
}

/// The bytes of standard base64; whitespace is skipped, anything else outside the alphabet is an error.
pub(crate) fn unbase64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return Err("base64 no válido".into()),
        };
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}
